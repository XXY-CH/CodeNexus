//! Published school rosters and cohort transitions.

use std::collections::{BTreeMap, BTreeSet};

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Grade {
    G10,
    G11,
    G12,
}

impl Grade {
    pub fn number(self) -> u8 {
        match self {
            Self::G10 => 10,
            Self::G11 => 11,
            Self::G12 => 12,
        }
    }
}

impl TryFrom<u8> for Grade {
    type Error = &'static str;

    fn try_from(number: u8) -> Result<Self, Self::Error> {
        match number {
            10 => Ok(Self::G10),
            11 => Ok(Self::G11),
            12 => Ok(Self::G12),
            _ => Err("invalid grade"),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum ClassLabel {
    Numeric(u32),
    Elective(u32),
    Academic(u32),
}

impl std::fmt::Display for ClassLabel {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Numeric(number) => write!(formatter, "{number}"),
            Self::Elective(number) => write!(formatter, "A{number}"),
            Self::Academic(number) => write!(formatter, "B{number}"),
        }
    }
}

impl ClassLabel {
    fn valid_for(self, grade: Grade) -> bool {
        match (grade, self) {
            (Grade::G10, Self::Numeric(n))
            | (Grade::G11 | Grade::G12, Self::Elective(n) | Self::Academic(n)) => n > 0,
            _ => false,
        }
    }
}

impl std::str::FromStr for ClassLabel {
    type Err = &'static str;

    fn from_str(label: &str) -> Result<Self, Self::Err> {
        let (number, constructor): (&str, fn(u32) -> Self) =
            if let Some(number) = label.strip_prefix('A') {
                (number, Self::Elective)
            } else if let Some(number) = label.strip_prefix('B') {
                (number, Self::Academic)
            } else {
                (label, Self::Numeric)
            };
        if number.starts_with('0') || !number.bytes().all(|byte| byte.is_ascii_digit()) {
            return Err("invalid class label");
        }
        number
            .parse()
            .map(constructor)
            .map_err(|_| "invalid class label")
    }
}

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub struct RosterScope {
    pub school_id: String,
    /// Calendar year in which the academic year begins.
    pub academic_year: u32,
    pub grade: Grade,
}

impl RosterScope {
    pub(crate) fn class_id(&self, label: ClassLabel) -> String {
        format!(
            "roster:{}:{}:{}:{}:{}",
            self.school_id.len(),
            self.school_id,
            self.academic_year,
            self.grade.number(),
            label
        )
    }

    fn at(&self, academic_year: u32, grade: Grade) -> Self {
        Self {
            school_id: self.school_id.clone(),
            academic_year,
            grade,
        }
    }

    fn next(&self) -> Option<Self> {
        let grade = match self.grade {
            Grade::G10 => Grade::G11,
            Grade::G11 => Grade::G12,
            Grade::G12 => return None,
        };
        Some(self.at(self.academic_year.checked_add(1)?, grade))
    }

    fn previous(&self) -> Option<Self> {
        let grade = match self.grade {
            Grade::G10 => return None,
            Grade::G11 => Grade::G10,
            Grade::G12 => Grade::G11,
        };
        Some(self.at(self.academic_year.checked_sub(1)?, grade))
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ClassRoster {
    pub label: ClassLabel,
    pub students: Vec<String>,
    pub teachers: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ClassMembership {
    pub students: BTreeSet<String>,
    pub teachers: BTreeSet<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RosterSnapshot {
    scope: RosterScope,
    classes: BTreeMap<ClassLabel, ClassMembership>,
    students: BTreeMap<String, ClassLabel>,
}

impl RosterSnapshot {
    fn new(scope: RosterScope, classes: Vec<ClassRoster>) -> Result<Self, RosterError> {
        if scope.school_id.trim().is_empty() || scope.academic_year == 0 {
            return Err(RosterError::InvalidScope);
        }
        let mut snapshot = Self {
            scope,
            classes: BTreeMap::new(),
            students: BTreeMap::new(),
        };
        for ClassRoster {
            label,
            students,
            teachers,
        } in classes
        {
            if !label.valid_for(snapshot.scope.grade) {
                return Err(RosterError::InvalidClassLabel(label));
            }
            if snapshot.classes.contains_key(&label) {
                return Err(RosterError::DuplicateClass(label));
            }
            let mut members = BTreeSet::new();
            for student in students {
                if student.trim().is_empty() {
                    return Err(RosterError::EmptyStudentId);
                }
                if snapshot.students.insert(student.clone(), label).is_some() {
                    return Err(RosterError::DuplicateStudent(student));
                }
                members.insert(student);
            }
            let mut instructors = BTreeSet::new();
            for teacher in teachers {
                if teacher.trim().is_empty() {
                    return Err(RosterError::EmptyTeacherId);
                }
                if !instructors.insert(teacher.clone()) {
                    return Err(RosterError::DuplicateTeacher { label, teacher });
                }
            }
            snapshot.classes.insert(
                label,
                ClassMembership {
                    students: members,
                    teachers: instructors,
                },
            );
        }
        Ok(snapshot)
    }

    pub fn scope(&self) -> &RosterScope {
        &self.scope
    }

    pub fn classes(&self) -> &BTreeMap<ClassLabel, ClassMembership> {
        &self.classes
    }

    pub fn student_class(&self, student: &str) -> Option<ClassLabel> {
        self.students.get(student).copied()
    }

    pub fn teacher_classes<'a>(
        &'a self,
        teacher: &'a str,
    ) -> impl Iterator<Item = ClassLabel> + 'a {
        self.classes
            .iter()
            .filter_map(move |(&label, class)| class.teachers.contains(teacher).then_some(label))
    }

    /// Stable identifier for submission and assignment contexts. The school ID
    /// includes a byte length so arbitrary IDs can contain delimiters.
    pub fn class_id(&self, label: ClassLabel) -> Option<String> {
        self.classes
            .contains_key(&label)
            .then(|| self.scope.class_id(label))
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RosterError {
    InvalidScope,
    InvalidClassLabel(ClassLabel),
    DuplicateClass(ClassLabel),
    EmptyStudentId,
    EmptyTeacherId,
    DuplicateStudent(String),
    DuplicateTeacher { label: ClassLabel, teacher: String },
    MissingSource,
    InvalidTransition,
    TransitionRequired,
    StudentSetMismatch,
    TeacherClassSetMismatch,
    PublishedConflict,
    StudentInAnotherGrade(String),
}

#[derive(Debug, Default)]
pub struct SchoolRosters {
    snapshots: BTreeMap<RosterScope, RosterSnapshot>,
}

impl SchoolRosters {
    pub fn snapshot(&self, scope: &RosterScope) -> Option<&RosterSnapshot> {
        self.snapshots.get(scope)
    }

    pub fn student_placement(
        &self,
        school_id: &str,
        academic_year: u32,
        student: &str,
    ) -> Option<(&RosterSnapshot, ClassLabel)> {
        let start = RosterScope {
            school_id: school_id.to_owned(),
            academic_year,
            grade: Grade::G10,
        };
        let end = start.at(academic_year, Grade::G12);
        self.snapshots.range(start..=end).find_map(|(_, snapshot)| {
            snapshot
                .student_class(student)
                .map(|label| (snapshot, label))
        })
    }

    /// Publish the first known snapshot for a cohort. Adjacent published
    /// snapshots require that cohort to use its grade transition.
    pub(crate) fn initialize(
        &mut self,
        scope: RosterScope,
        classes: Vec<ClassRoster>,
    ) -> Result<(), RosterError> {
        let snapshot = RosterSnapshot::new(scope, classes)?;
        let scope = snapshot.scope();
        if scope
            .previous()
            .is_some_and(|previous| self.snapshots.contains_key(&previous))
            || (!self.snapshots.contains_key(scope)
                && scope
                    .next()
                    .is_some_and(|next| self.snapshots.contains_key(&next)))
        {
            return Err(RosterError::TransitionRequired);
        }
        self.publish(snapshot)
    }

    /// Publish next year's G11 roster using a complete assignment of G10 students.
    pub(crate) fn regroup(
        &mut self,
        source: &RosterScope,
        classes: Vec<ClassRoster>,
    ) -> Result<(), RosterError> {
        if source.grade != Grade::G10 {
            return Err(RosterError::InvalidTransition);
        }
        let destination = source.next().ok_or(RosterError::InvalidTransition)?;
        let source = self.snapshot(source).ok_or(RosterError::MissingSource)?;
        let snapshot = RosterSnapshot::new(destination, classes)?;
        if source.students.keys().ne(snapshot.students.keys()) {
            return Err(RosterError::StudentSetMismatch);
        }
        self.publish(snapshot)
    }

    /// Publish next year's G12 roster with unchanged student classes and a
    /// fresh teacher list for each class. An unstaffed class has an empty set.
    pub(crate) fn promote(
        &mut self,
        source: &RosterScope,
        teachers: BTreeMap<ClassLabel, BTreeSet<String>>,
    ) -> Result<(), RosterError> {
        if source.grade != Grade::G11 {
            return Err(RosterError::InvalidTransition);
        }
        let destination = source.next().ok_or(RosterError::InvalidTransition)?;
        let source = self.snapshot(source).ok_or(RosterError::MissingSource)?;
        if source.classes.keys().ne(teachers.keys()) {
            return Err(RosterError::TeacherClassSetMismatch);
        }
        let classes = teachers
            .into_iter()
            .map(|(label, teachers)| ClassRoster {
                label,
                students: source.classes[&label].students.iter().cloned().collect(),
                teachers: teachers.into_iter().collect(),
            })
            .collect();
        self.publish(RosterSnapshot::new(destination, classes)?)
    }

    fn publish(&mut self, snapshot: RosterSnapshot) -> Result<(), RosterError> {
        if let Some(published) = self.snapshot(&snapshot.scope) {
            return if *published == snapshot {
                Ok(())
            } else {
                Err(RosterError::PublishedConflict)
            };
        }
        for grade in [Grade::G10, Grade::G11, Grade::G12] {
            let scope = snapshot.scope.at(snapshot.scope.academic_year, grade);
            if let Some(other_grade) = self.snapshot(&scope) {
                if let Some(student) = snapshot
                    .students
                    .keys()
                    .find(|student| other_grade.students.contains_key(*student))
                {
                    return Err(RosterError::StudentInAnotherGrade(student.clone()));
                }
            }
        }
        self.snapshots.insert(snapshot.scope.clone(), snapshot);
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use ClassLabel::{Academic, Elective, Numeric};

    fn scope(academic_year: u32, grade: Grade) -> RosterScope {
        RosterScope {
            school_id: "school:1".into(),
            academic_year,
            grade,
        }
    }

    fn class(label: ClassLabel, students: &[&str], teachers: &[&str]) -> ClassRoster {
        ClassRoster {
            label,
            students: students.iter().map(|id| (*id).into()).collect(),
            teachers: teachers.iter().map(|id| (*id).into()).collect(),
        }
    }

    #[test]
    fn regrouping_is_atomic_and_retries_preserve_published_classes() {
        let mut rosters = SchoolRosters::default();
        let g10 = scope(2025, Grade::G10);
        let g11 = scope(2026, Grade::G11);
        rosters
            .initialize(g10.clone(), vec![class(Numeric(19), &["a", "b"], &[])])
            .unwrap();
        assert_eq!(
            rosters.regroup(&g10, vec![class(Elective(1), &["a", "c"], &[])]),
            Err(RosterError::StudentSetMismatch)
        );
        assert_eq!(
            rosters.regroup(
                &g10,
                vec![
                    class(Elective(1), &["a"], &[]),
                    class(Academic(1), &["a", "b"], &[]),
                ],
            ),
            Err(RosterError::DuplicateStudent("a".into()))
        );
        assert!(rosters.snapshot(&g11).is_none());
        let next = vec![
            class(Elective(1), &["a"], &["t1", "t2"]),
            class(Academic(1), &["b"], &["t1"]),
        ];
        assert_eq!(
            rosters.initialize(g11.clone(), next.clone()),
            Err(RosterError::TransitionRequired)
        );
        rosters.regroup(&g10, next.clone()).unwrap();
        rosters
            .regroup(&g10, next.into_iter().rev().collect())
            .unwrap();
        assert_eq!(
            rosters.regroup(&g10, vec![class(Academic(2), &["a", "b"], &[])]),
            Err(RosterError::PublishedConflict)
        );
        let snapshot = rosters.snapshot(&g11).unwrap();
        assert_eq!(snapshot.student_class("a"), Some(Elective(1)));
        assert_eq!(
            snapshot.teacher_classes("t1").collect::<Vec<_>>(),
            vec![Elective(1), Academic(1)]
        );
        assert_eq!(
            rosters.student_placement("school:1", 2026, "b"),
            Some((snapshot, Academic(1)))
        );
        assert_eq!(
            rosters.snapshot(&g10).unwrap().student_class("a"),
            Some(Numeric(19))
        );
    }

    #[test]
    fn promotion_keeps_classes_and_uses_explicit_new_teacher_assignments() {
        let mut rosters = SchoolRosters::default();
        let g11 = scope(2025, Grade::G11);
        let g12 = scope(2026, Grade::G12);
        rosters
            .initialize(
                g11.clone(),
                vec![
                    class(Elective(4), &["a"], &["former"]),
                    class(Academic(6), &["b"], &["former"]),
                ],
            )
            .unwrap();
        assert_eq!(
            rosters.promote(&g11, BTreeMap::new()),
            Err(RosterError::TeacherClassSetMismatch)
        );
        assert!(rosters.snapshot(&g12).is_none());
        let teachers = BTreeMap::from([
            (Elective(4), BTreeSet::from(["teacher".into()])),
            (Academic(6), BTreeSet::new()),
        ]);
        rosters.promote(&g11, teachers.clone()).unwrap();
        rosters.promote(&g11, teachers).unwrap();
        let current = rosters.snapshot(&g12).unwrap();
        let previous = rosters.snapshot(&g11).unwrap();
        assert_eq!(current.student_class("a"), Some(Elective(4)));
        assert_eq!(current.student_class("b"), Some(Academic(6)));
        assert_eq!(current.teacher_classes("teacher").next(), Some(Elective(4)));
        assert_eq!(current.teacher_classes("former").count(), 0);
        assert_eq!(previous.teacher_classes("former").count(), 2);
        assert_ne!(
            current.class_id(Elective(4)),
            previous.class_id(Elective(4))
        );
        assert_eq!(
            current.class_id(Elective(4)).as_deref(),
            Some("roster:8:school:1:2026:12:A4")
        );
        assert_eq!(current.class_id(Elective(5)), None);
    }

    #[test]
    fn student_school_year_placement_is_unique_even_during_transitions() {
        let mut rosters = SchoolRosters::default();
        let g11 = scope(2025, Grade::G11);
        let next_g10 = scope(2026, Grade::G10);
        let g12 = scope(2026, Grade::G12);
        rosters
            .initialize(g11.clone(), vec![class(Academic(2), &["a"], &[])])
            .unwrap();
        assert_eq!(
            rosters.initialize(
                scope(2024, Grade::G10),
                vec![class(Numeric(3), &["a"], &[])]
            ),
            Err(RosterError::TransitionRequired)
        );
        rosters
            .initialize(next_g10, vec![class(Numeric(7), &["a"], &[])])
            .unwrap();
        let duplicate = Err(RosterError::StudentInAnotherGrade("a".into()));
        assert_eq!(
            rosters.promote(&g11, BTreeMap::from([(Academic(2), BTreeSet::new())])),
            duplicate
        );
        assert!(rosters.snapshot(&g12).is_none());
        assert_eq!(
            rosters.initialize(
                scope(2026, Grade::G11),
                vec![class(Academic(6), &["a"], &[])]
            ),
            duplicate
        );
        let another_school = RosterScope {
            school_id: "another".into(),
            ..g12
        };
        rosters
            .initialize(
                another_school.clone(),
                vec![class(Academic(2), &["a"], &[])],
            )
            .unwrap();
        assert_eq!(
            rosters
                .student_placement("another", 2026, "a")
                .unwrap()
                .0
                .scope(),
            &another_school
        );
    }
}
