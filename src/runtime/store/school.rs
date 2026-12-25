use std::collections::{BTreeMap, BTreeSet};

use postgres::{GenericClient, IsolationLevel, Transaction};
use serde_json::Value;

use super::Store;
use crate::administration::SchoolAdministrators;
use crate::identity::Principal;
use crate::roster::{
    ClassLabel, ClassRoster, Grade, RosterError, RosterScope, RosterSnapshot, SchoolRosters,
};
use crate::runtime::Result;

/// A class visible to its member in a published academic year. Student IDs
/// are intentionally absent, including when a student reads their own class.
#[derive(Debug, PartialEq, Eq, serde::Serialize)]
pub struct MyClass {
    pub class_id: String,
    pub school_id: String,
    pub academic_year: u32,
    pub grade: u8,
    pub label: String,
    pub teachers: Vec<String>,
}

#[derive(Debug)]
pub enum SchoolRosterError {
    AccessDenied,
    InvalidMembers,
    Publication(RosterError),
}

impl std::fmt::Display for SchoolRosterError {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::AccessDenied => formatter.write_str("school access denied"),
            Self::InvalidMembers => formatter
                .write_str("school members must be enabled accounts with the expected roles"),
            Self::Publication(error) => write!(formatter, "roster publication rejected: {error:?}"),
        }
    }
}

impl std::error::Error for SchoolRosterError {}

enum Publication {
    Initialize(Vec<ClassRoster>),
    Regroup(Vec<ClassRoster>),
    Promote(BTreeMap<ClassLabel, BTreeSet<String>>),
}

impl Store {
    /// Discover a student's classes or a teacher's assigned classes, newest year
    /// first. Supply a year to restrict discovery to that roster snapshot.
    pub fn my_classes(
        &mut self,
        principal: &Principal,
        academic_year: Option<u32>,
    ) -> Result<Vec<MyClass>> {
        let member_column = match principal.role() {
            crate::identity::Role::Student => 1_i32,
            crate::identity::Role::Teacher => 2_i32,
        };
        let rows = self.client.query(
            "SELECT school_id, academic_year, grade, c.members->>0, c.members->2
             FROM public.codenexus_v2_school_rosters r
             CROSS JOIN LATERAL jsonb_array_elements(r.classes) WITH ORDINALITY c(members, pos)
             WHERE ($2::bigint IS NULL OR academic_year = $2)
               AND classes @> jsonb_build_array(jsonb_build_array(jsonb_build_array($1::text)))
               AND (c.members->$3::integer) ? $1
             ORDER BY academic_year DESC, school_id COLLATE \"C\", grade, c.pos",
            &[
                &principal.id(),
                &academic_year.map(i64::from),
                &member_column,
            ],
        )?;
        rows.iter()
            .map(|row| {
                let grade: i16 = row.get(2);
                let scope = RosterScope {
                    school_id: row.get(0),
                    academic_year: row.get::<_, i64>(1).try_into()?,
                    grade: stored_grade(grade)?,
                };
                let label: String = row.get(3);
                Ok(MyClass {
                    class_id: scope.class_id(parse_label(&label)?),
                    school_id: scope.school_id,
                    academic_year: scope.academic_year,
                    grade: grade.try_into()?,
                    label,
                    teachers: serde_json::from_value(row.get(4))?,
                })
            })
            .collect()
    }

    /// Resolve the immutable calendar-year snapshot inside the store, so a
    /// teacher can publish without receiving the school's full roster.
    pub fn publish_roster_assignment(
        &mut self,
        actor: &Principal,
        scope: &RosterScope,
        label: ClassLabel,
        assignment: super::AssignmentDefinition<'_>,
    ) -> Result<String> {
        if actor.role() != crate::identity::Role::Teacher {
            return Err("assignment publication requires a teacher".into());
        }
        let row = self
            .client
            .query_opt(
                "SELECT classes FROM public.codenexus_v2_school_rosters
             WHERE school_id = $1 AND academic_year = $2 AND grade = $3",
                &[
                    &scope.school_id,
                    &i64::from(scope.academic_year),
                    &grade_number(scope.grade),
                ],
            )?
            .ok_or("no published roster for this scope")?;
        let mut rosters = SchoolRosters::default();
        rosters
            .initialize(scope.clone(), decode_classes(row.get(0))?)
            .map_err(|error| format!("roster publication rejected: {error:?}"))?;
        let snapshot = rosters.snapshot(scope).ok_or("missing published roster")?;
        self.publish_assignment(actor, snapshot, label, assignment)
    }

    pub fn publish_roster_assignment_with_tiers(
        &mut self,
        actor: &Principal,
        scope: &RosterScope,
        label: ClassLabel,
        assignment: super::AssignmentDefinition<'_>,
        target_tiers: Option<&[String]>,
    ) -> Result<String> {
        if actor.role() != crate::identity::Role::Teacher {
            return Err("assignment publication requires a teacher".into());
        }
        let row = self
            .client
            .query_opt(
                "SELECT classes FROM public.codenexus_v2_school_rosters
                 WHERE school_id = $1 AND academic_year = $2 AND grade = $3",
                &[
                    &scope.school_id,
                    &i64::from(scope.academic_year),
                    &grade_number(scope.grade),
                ],
            )?
            .ok_or("no published roster for this scope")?;
        let mut rosters = SchoolRosters::default();
        rosters
            .initialize(scope.clone(), decode_classes(row.get(0))?)
            .map_err(|error| format!("roster publication rejected: {error:?}"))?;
        let snapshot = rosters.snapshot(scope).ok_or("missing published roster")?;
        self.publish_assignment_with_tiers(actor, snapshot, label, assignment, target_tiers)
    }

    /// Resolve an opaque class ID through the teacher's actual roster membership.
    pub fn publish_roster_assignment_in_class(
        &mut self,
        actor: &Principal,
        class_id: &str,
        assignment: super::AssignmentDefinition<'_>,
    ) -> Result<super::AssignmentDetail> {
        self.publish_roster_assignment_in_class_with_tiers(actor, class_id, assignment, None)
    }

    pub fn publish_roster_assignment_in_class_with_tiers(
        &mut self,
        actor: &Principal,
        class_id: &str,
        assignment: super::AssignmentDefinition<'_>,
        target_tiers: Option<&[String]>,
    ) -> Result<super::AssignmentDetail> {
        if actor.role() != crate::identity::Role::Teacher {
            return Err(super::AssignmentPublishError::ClassNotFound.into());
        }
        let normalized_tiers = super::teaching_workflow::normalize_target_tiers(target_tiers)
            .map_err(|_| super::AssignmentPublishError::Invalid)?;
        let class = self
            .my_classes(actor, None)?
            .into_iter()
            .find(|class| class.class_id == class_id)
            .ok_or(super::AssignmentPublishError::ClassNotFound)?;
        let scope = RosterScope {
            school_id: class.school_id,
            academic_year: class.academic_year,
            grade: stored_grade(class.grade.into())?,
        };
        let published_id = self.publish_roster_assignment_with_tiers(
            actor,
            &scope,
            parse_label(&class.label)?,
            assignment,
            normalized_tiers.as_deref(),
        )?;
        Ok(super::AssignmentDetail {
            class_id: published_id,
            assignment_id: assignment.assignment_id.into(),
            problem_id: assignment.problem_id.into(),
            revision: assignment.revision.into(),
            deadline: assignment.deadline,
            target_tiers: normalized_tiers,
        })
    }

    pub(super) fn roster_class(
        client: &mut impl GenericClient,
        actor: &Principal,
        class: &MyClass,
    ) -> Result<ClassRoster> {
        let label = parse_label(&class.label)?;
        let row = client.query_opt(
            "SELECT classes FROM public.codenexus_v2_school_rosters
             WHERE school_id = $1 AND academic_year = $2 AND grade = $3
             FOR SHARE",
            &[
                &class.school_id,
                &i64::from(class.academic_year),
                &i16::from(class.grade),
            ],
        )?;
        let members = row
            .map(|row| decode_classes(row.get(0)))
            .transpose()?
            .unwrap_or_default()
            .into_iter()
            .find(|roster| {
                roster.label == label && roster.teachers.iter().any(|id| id == actor.id())
            });
        Ok(members.ok_or(super::AssignmentPublishError::ClassNotFound)?)
    }

    /// Trusted provisioning entry point. An empty list revokes the school's grants.
    pub fn set_school_admins(&mut self, school_id: &str, teacher_ids: &[String]) -> Result<()> {
        let mut tx = self
            .client
            .build_transaction()
            .isolation_level(IsolationLevel::ReadCommitted)
            .start()?;
        lock_school(&mut tx, school_id)?;
        let teachers = teacher_ids.iter().cloned().collect::<BTreeSet<_>>();
        if !teachers.is_empty() {
            verify_accounts(&mut tx, &BTreeSet::new(), &teachers)?;
        }
        tx.execute(
            "DELETE FROM public.codenexus_v2_school_admins WHERE school_id = $1",
            &[&school_id],
        )?;
        if !teachers.is_empty() {
            tx.execute(
                "INSERT INTO public.codenexus_v2_school_admins (school_id, teacher_id)
                 SELECT $1, unnest($2::text[])",
                &[&school_id, &teachers.iter().collect::<Vec<_>>()],
            )?;
        }
        tx.commit()?;
        Ok(())
    }

    /// Current effective grants for trusted service code.
    pub fn school_admins(&mut self, school_id: &str) -> Result<SchoolAdministrators> {
        if school_id.is_empty() || school_id.contains('\0') {
            return Ok(SchoolAdministrators::default());
        }
        load_grants(&mut self.client, school_id)
    }

    /// Full roster snapshots include all student IDs and are school-admin only.
    pub fn roster_snapshot(
        &mut self,
        actor: &Principal,
        scope: &RosterScope,
    ) -> Result<Option<RosterSnapshot>> {
        let mut tx = self
            .client
            .build_transaction()
            .isolation_level(IsolationLevel::ReadCommitted)
            .read_only(true)
            .start()?;
        lock_school_shared(&mut tx, &scope.school_id)?;
        let grants = load_grants(&mut tx, &scope.school_id)?;
        if !grants.can_administer(actor, &scope.school_id) {
            return Err(SchoolRosterError::AccessDenied.into());
        }
        let snapshot = load_rosters(&mut tx, &scope.school_id)?
            .snapshot(scope)
            .cloned();
        tx.commit()?;
        Ok(snapshot)
    }

    pub fn initialize_roster(
        &mut self,
        actor: &Principal,
        scope: &RosterScope,
        classes: Vec<ClassRoster>,
    ) -> Result<RosterSnapshot> {
        self.publish_roster(actor, scope, Publication::Initialize(classes))
    }

    pub fn regroup_roster(
        &mut self,
        actor: &Principal,
        source: &RosterScope,
        classes: Vec<ClassRoster>,
    ) -> Result<RosterSnapshot> {
        self.publish_roster(actor, source, Publication::Regroup(classes))
    }

    pub fn promote_roster(
        &mut self,
        actor: &Principal,
        source: &RosterScope,
        teachers: BTreeMap<ClassLabel, BTreeSet<String>>,
    ) -> Result<RosterSnapshot> {
        self.publish_roster(actor, source, Publication::Promote(teachers))
    }

    fn publish_roster(
        &mut self,
        actor: &Principal,
        scope: &RosterScope,
        publication: Publication,
    ) -> Result<RosterSnapshot> {
        let mut tx = self
            .client
            .build_transaction()
            .isolation_level(IsolationLevel::ReadCommitted)
            .start()?;
        lock_school(&mut tx, &scope.school_id)?;
        let grants = load_grants(&mut tx, &scope.school_id)?;
        if !grants.can_administer(actor, &scope.school_id) {
            return Err(SchoolRosterError::AccessDenied.into());
        }
        // Keep account role/enabled changes ordered with publication.
        verify_accounts(
            &mut tx,
            &BTreeSet::new(),
            &BTreeSet::from([actor.id().to_owned()]),
        )?;
        let mut rosters = load_rosters(&mut tx, &scope.school_id)?;
        let administration = rosters
            .administer(actor, &grants, scope)
            .map_err(|_| SchoolRosterError::AccessDenied)?;
        let (operation, next_grade, validation) = match publication {
            Publication::Initialize(classes) => {
                ("initialize", None, administration.initialize(classes))
            }
            Publication::Regroup(classes) => {
                ("regroup", Some(Grade::G11), administration.regroup(classes))
            }
            Publication::Promote(teachers) => (
                "promote",
                Some(Grade::G12),
                administration.promote(teachers),
            ),
        };
        validation.map_err(SchoolRosterError::Publication)?;
        let destination = match next_grade {
            Some(grade) => RosterScope {
                school_id: scope.school_id.clone(),
                academic_year: scope
                    .academic_year
                    .checked_add(1)
                    .ok_or("invalid academic year")?,
                grade,
            },
            None => scope.clone(),
        };
        let snapshot = rosters
            .snapshot(&destination)
            .ok_or("published roster missing")?
            .clone();
        let classes = encode_classes(&snapshot)?;
        let year = i64::from(destination.academic_year);
        let grade = grade_number(destination.grade);
        let existing = tx.query_opt(
            "SELECT publication FROM public.codenexus_v2_school_rosters
             WHERE school_id = $1 AND academic_year = $2 AND grade = $3",
            &[&scope.school_id, &year, &grade],
        )?;
        if let Some(existing) = existing {
            if existing.get::<_, &str>(0) != operation {
                return Err(SchoolRosterError::Publication(RosterError::PublishedConflict).into());
            }
        } else {
            let students = snapshot
                .classes()
                .values()
                .flat_map(|class| class.students.iter().cloned())
                .collect();
            let teachers = snapshot
                .classes()
                .values()
                .flat_map(|class| class.teachers.iter().cloned())
                .collect();
            verify_accounts(&mut tx, &students, &teachers)?;
            tx.execute(
                "INSERT INTO public.codenexus_v2_school_rosters
                     (school_id, academic_year, grade, publication, classes)
                 VALUES ($1, $2, $3, $4, $5)",
                &[&scope.school_id, &year, &grade, &operation, &classes],
            )?;
        }
        tx.commit()?;
        Ok(snapshot)
    }
}

pub(super) fn lock_school(tx: &mut Transaction<'_>, school_id: &str) -> Result<()> {
    if school_id.trim().is_empty() || school_id.contains('\0') {
        return Err("invalid school ID".into());
    }
    tx.query_one(
        "SELECT pg_advisory_xact_lock(hashtextextended($1, 1129207347::bigint))",
        &[&school_id],
    )?;
    Ok(())
}

fn lock_school_shared(tx: &mut Transaction<'_>, school_id: &str) -> Result<()> {
    if school_id.trim().is_empty() || school_id.contains('\0') {
        return Err("invalid school ID".into());
    }
    tx.query_one(
        "SELECT pg_advisory_xact_lock_shared(hashtextextended($1, 1129207347::bigint))",
        &[&school_id],
    )?;
    Ok(())
}

fn load_grants(client: &mut impl GenericClient, school_id: &str) -> Result<SchoolAdministrators> {
    let ids = client.query(
        "SELECT grants.teacher_id FROM public.codenexus_v2_school_admins AS grants
         JOIN public.codenexus_v2_accounts AS account ON account.id = grants.teacher_id
         WHERE grants.school_id = $1 AND account.role = 'teacher' AND account.enabled",
        &[&school_id],
    )?;
    let mut grants = SchoolAdministrators::default();
    grants.set_admins(school_id, ids.iter().map(|row| row.get::<_, &str>(0)));
    Ok(grants)
}

fn verify_accounts(
    tx: &mut Transaction<'_>,
    students: &BTreeSet<String>,
    teachers: &BTreeSet<String>,
) -> Result<()> {
    let ids: Vec<_> = students.union(teachers).map(String::as_str).collect();
    let rows = tx.query(
        "SELECT id, role FROM public.codenexus_v2_accounts
         WHERE id = ANY($1) AND enabled ORDER BY id FOR SHARE",
        &[&ids],
    )?;
    let mut valid_students = BTreeSet::new();
    let mut valid_teachers = BTreeSet::new();
    for row in rows {
        let id = row.get::<_, String>(0);
        match row.get::<_, &str>(1) {
            "student" => {
                valid_students.insert(id);
            }
            "teacher" => {
                valid_teachers.insert(id);
            }
            _ => return Err("unknown school account role".into()),
        }
    }
    if valid_students != *students || valid_teachers != *teachers {
        return Err(SchoolRosterError::InvalidMembers.into());
    }
    Ok(())
}

fn load_rosters(tx: &mut Transaction<'_>, school_id: &str) -> Result<SchoolRosters> {
    let mut rosters = SchoolRosters::default();
    for row in tx.query(
        "SELECT academic_year, grade, publication, classes
         FROM public.codenexus_v2_school_rosters WHERE school_id = $1
         ORDER BY academic_year, grade",
        &[&school_id],
    )? {
        let year: u32 = row.get::<_, i64>(0).try_into()?;
        let grade = stored_grade(row.get(1))?;
        let scope = RosterScope {
            school_id: school_id.to_owned(),
            academic_year: year,
            grade,
        };
        let classes = decode_classes(row.get(3))?;
        match (row.get::<_, &str>(2), grade) {
            ("initialize", _) => rosters.initialize(scope.clone(), classes.clone()),
            ("regroup", Grade::G11) => {
                rosters.regroup(&prior_scope(&scope, Grade::G10)?, classes.clone())
            }
            ("promote", Grade::G12) => rosters.promote(
                &prior_scope(&scope, Grade::G11)?,
                classes
                    .iter()
                    .map(|class| (class.label, class.teachers.iter().cloned().collect()))
                    .collect(),
            ),
            _ => return Err("invalid stored roster publication".into()),
        }
        .map_err(|error| format!("roster publication rejected: {error:?}"))?;
        let snapshot = rosters.snapshot(&scope).ok_or("stored roster missing")?;
        if encode_classes(snapshot)? != encode_class_rows(classes)? {
            return Err("stored roster does not match its publication".into());
        }
    }
    Ok(rosters)
}

fn prior_scope(destination: &RosterScope, grade: Grade) -> Result<RosterScope> {
    Ok(RosterScope {
        school_id: destination.school_id.clone(),
        academic_year: destination
            .academic_year
            .checked_sub(1)
            .ok_or("invalid prior academic year")?,
        grade,
    })
}

pub(super) fn grade_number(grade: Grade) -> i16 {
    match grade {
        Grade::G10 => 10,
        Grade::G11 => 11,
        Grade::G12 => 12,
    }
}

fn encode_classes(snapshot: &RosterSnapshot) -> Result<Value> {
    encode_class_rows(
        snapshot
            .classes()
            .iter()
            .map(|(&label, class)| ClassRoster {
                label,
                students: class.students.iter().cloned().collect(),
                teachers: class.teachers.iter().cloned().collect(),
            }),
    )
}

fn encode_class_rows(classes: impl IntoIterator<Item = ClassRoster>) -> Result<Value> {
    let rows: Vec<_> = classes
        .into_iter()
        .map(|class| (class.label.to_string(), class.students, class.teachers))
        .collect();
    Ok(serde_json::to_value(rows)?)
}

fn decode_classes(value: Value) -> Result<Vec<ClassRoster>> {
    let rows: Vec<(String, Vec<String>, Vec<String>)> = serde_json::from_value(value)?;
    rows.into_iter()
        .map(|(label, students, teachers)| {
            Ok(ClassRoster {
                label: parse_label(&label)?,
                students,
                teachers,
            })
        })
        .collect()
}

fn stored_grade(number: i16) -> Result<Grade> {
    match number {
        10 => Ok(Grade::G10),
        11 => Ok(Grade::G11),
        12 => Ok(Grade::G12),
        _ => Err("invalid stored grade".into()),
    }
}

fn parse_label(label: &str) -> Result<ClassLabel> {
    Ok(if let Some(number) = label.strip_prefix('A') {
        ClassLabel::Elective(number.parse()?)
    } else if let Some(number) = label.strip_prefix('B') {
        ClassLabel::Academic(number.parse()?)
    } else {
        ClassLabel::Numeric(label.parse()?)
    })
}
