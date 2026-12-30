//! Core school admin RBAC grants (`codenexus_v2_school_admins`) and read-only class
//! discovery (`codenexus_v2_school_rosters`). All roster writes live exclusively in `codenexus-teaching`.

use std::collections::BTreeSet;

use postgres::{GenericClient, IsolationLevel, Transaction};

use super::Store;
use crate::administration::SchoolAdministrators;
use crate::identity::Principal;
use crate::roster::{ClassLabel, Grade, RosterError, RosterScope};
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

pub fn my_classes_for_client(
    client: &mut impl GenericClient,
    principal: &Principal,
    academic_year: Option<u32>,
) -> Result<Vec<MyClass>> {
    my_classes_from_table(
        client,
        "public.codenexus_v2_core_proj_school_rosters",
        principal,
        academic_year,
    )
}

pub fn my_classes_from_table(
    client: &mut impl GenericClient,
    roster_table: &str,
    principal: &Principal,
    academic_year: Option<u32>,
) -> Result<Vec<MyClass>> {
    debug_assert!(
        roster_table.starts_with("public.codenexus_v2_")
            && roster_table.ends_with("school_rosters")
            && roster_table
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'_'))
    );
    let member_column = match principal.role() {
        crate::identity::Role::Student => 1_i32,
        crate::identity::Role::Teacher => 2_i32,
    };
    let query = format!(
        "SELECT school_id, academic_year, grade, c.members->>0, c.members->2
         FROM {roster_table} r
         CROSS JOIN LATERAL jsonb_array_elements(r.classes) WITH ORDINALITY c(members, pos)
         WHERE ($2::bigint IS NULL OR academic_year = $2)
           AND classes @> jsonb_build_array(jsonb_build_array(jsonb_build_array($1::text)))
           AND (c.members->$3::integer) ? $1
         ORDER BY academic_year DESC, school_id COLLATE \"C\", grade, c.pos"
    );
    let rows = client.query(
        &query,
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

impl Store {
    pub fn my_classes(
        &mut self,
        principal: &Principal,
        academic_year: Option<u32>,
    ) -> Result<Vec<MyClass>> {
        my_classes_for_client(&mut self.client, principal, academic_year)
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

pub(super) fn grade_number(grade: Grade) -> i16 {
    match grade {
        Grade::G10 => 10,
        Grade::G11 => 11,
        Grade::G12 => 12,
    }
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
