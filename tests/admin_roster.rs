use std::collections::{BTreeMap, BTreeSet};

use codenexus_core::administration::SchoolAdministrators;
use codenexus_core::assignment::{teacher_classroom_report, TeacherReportError};
use codenexus_core::identity::{hash_password, login, AccountRecord, Role};
use codenexus_core::roster::{ClassLabel, ClassRoster, Grade, RosterScope, SchoolRosters};

#[test]
fn roster_administration_follows_current_school_grants_and_preserves_teacher_access() {
    let password = "example school password";
    let hash = hash_password(password).unwrap();
    let authenticate = |id, role| {
        login(
            &AccountRecord {
                id,
                enabled: true,
                role,
                password_hash: &hash,
            },
            password,
        )
        .unwrap()
    };
    let delegated_teacher = authenticate("delegated-teacher", "teacher");
    let administrator = authenticate("administrator", "admin");
    let ordinary_teacher = authenticate("ordinary-teacher", "teacher");
    let student = authenticate("learner", "student");
    assert_eq!(delegated_teacher.role(), Role::Teacher);
    assert_eq!(administrator.role(), Role::Teacher);
    assert_eq!(student.role(), Role::Student);

    let grade_10 = RosterScope {
        school_id: "school-a".into(),
        academic_year: 2026,
        grade: Grade::G10,
    };
    let grade_11 = RosterScope {
        academic_year: 2027,
        grade: Grade::G11,
        ..grade_10.clone()
    };
    let grade_12 = RosterScope {
        academic_year: 2028,
        grade: Grade::G12,
        ..grade_11.clone()
    };
    let other_school = RosterScope {
        school_id: "school-b".into(),
        ..grade_10.clone()
    };
    let mut rosters = SchoolRosters::default();
    let mut grants = SchoolAdministrators::default();
    assert!(rosters
        .administer(&administrator, &grants, &grade_10)
        .is_err());
    grants.set_admins(
        &grade_10.school_id,
        [delegated_teacher.id(), administrator.id(), student.id()],
    );
    assert!(rosters
        .administer(&ordinary_teacher, &grants, &grade_10)
        .is_err());
    assert!(rosters.administer(&student, &grants, &grade_10).is_err());
    assert!(rosters
        .administer(&administrator, &grants, &other_school)
        .is_err());

    let initial_label = ClassLabel::Numeric(3);
    let elective_label = ClassLabel::Elective(2);
    rosters
        .administer(&delegated_teacher, &grants, &grade_10)
        .unwrap()
        .initialize(vec![ClassRoster {
            label: initial_label,
            students: vec![student.id().into()],
            teachers: vec![ordinary_teacher.id().into()],
        }])
        .unwrap();
    assert_eq!(
        teacher_classroom_report(
            &rosters,
            &grade_10,
            initial_label,
            &administrator,
            "weekly",
            &[],
            [],
        ),
        Err(TeacherReportError::ClassNotAssigned)
    );
    rosters
        .administer(&administrator, &grants, &grade_10)
        .unwrap()
        .regroup(vec![ClassRoster {
            label: elective_label,
            students: vec![student.id().into()],
            teachers: vec![administrator.id().into()],
        }])
        .unwrap();
    rosters
        .administer(&administrator, &grants, &grade_11)
        .unwrap()
        .promote(BTreeMap::from([(
            elective_label,
            BTreeSet::from([ordinary_teacher.id().into()]),
        )]))
        .unwrap();

    grants.set_admins(&grade_10.school_id, [delegated_teacher.id()]);
    assert!(rosters
        .administer(&administrator, &grants, &grade_11)
        .is_err());
    assert!(rosters.snapshot(&other_school).is_none());
    let promoted = rosters.snapshot(&grade_12).unwrap();
    assert_eq!(promoted.student_class(student.id()), Some(elective_label));
    assert_eq!(
        promoted
            .teacher_classes(ordinary_teacher.id())
            .collect::<Vec<_>>(),
        vec![elective_label]
    );
    assert_eq!(promoted.teacher_classes(administrator.id()).count(), 0);
    assert!(teacher_classroom_report(
        &rosters,
        &grade_11,
        elective_label,
        &administrator,
        "weekly",
        &[],
        [],
    )
    .is_ok());
}
