use codenexus_core::ide::{submit, AuthorizedProblem, JobReceipt, Language};
use codenexus_core::identity::{hash_password, login, AccountRecord, Role};
use codenexus_core::judging::SubmissionContext;
use codenexus_core::progression::Difficulty;
use codenexus_core::roster::{ClassLabel, ClassRoster, Grade, RosterScope};
use codenexus_core::runtime::store::{
    catalog::ProblemPublication, ContestDefinition, ContestEligibility, ContestOptions,
    ContestProblem, ContestRosterAudience, PublicProblem, Store,
};
use codenexus_core::runtime::TestCase;
use codenexus_teaching::TeachingStore;
use postgres::{Client, NoTls};

#[test]
#[ignore = "requires a dedicated empty PostgreSQL database"]
fn restricted_enrollment_uses_authorized_private_roster_snapshots() {
    let url = std::env::var("CODENEXUS_TEST_DATABASE_URL").unwrap();
    let mut store = Store::connect(&url).unwrap();
    store.init().unwrap();
    let mut teaching = TeachingStore::connect(&url).unwrap();
    let mut db = Client::connect(&url, NoTls).unwrap();
    let now: i64 = db
        .query_one(
            "SELECT floor(extract(epoch FROM statement_timestamp()))::bigint",
            &[],
        )
        .unwrap()
        .get(0);
    let password = "contest eligibility fixture password";
    let hash = hash_password(password).unwrap();
    let mut actor = |id, role: Role| {
        store.create_account(id, role, password).unwrap();
        login(
            &AccountRecord {
                id,
                role: match role {
                    Role::Teacher => "teacher",
                    Role::Student => "student",
                },
                enabled: true,
                password_hash: &hash,
            },
            password,
        )
        .unwrap()
    };
    let admin = actor("school-admin", Role::Teacher);
    let teacher = actor("class-teacher", Role::Teacher);
    let outsider = actor("other-teacher", Role::Teacher);
    let member = actor("class-member", Role::Student);
    let peer = actor("other-class-member", Role::Student);
    let invite = actor("explicit-invite", Role::Student);
    let newcomer = actor("new-year-member", Role::Student);
    let older_student = actor("grade-eleven-member", Role::Student);
    let disabled = actor("disabled-student", Role::Student);
    store.set_account_enabled(disabled.id(), false).unwrap();
    store
        .set_school_admins("school", &[admin.id().to_owned()])
        .unwrap();
    let grade = RosterScope {
        school_id: "school".into(),
        academic_year: 2026,
        grade: Grade::G10,
    };
    let class = |number, student: &str, teacher: &str| ClassRoster {
        label: ClassLabel::Numeric(number),
        students: vec![student.into()],
        teachers: vec![teacher.into()],
    };
    teaching
        .initialize_roster(
            &admin,
            &grade,
            vec![
                class(1, member.id(), teacher.id()),
                class(2, peer.id(), outsider.id()),
            ],
        )
        .unwrap();
    store
        .publish(
            "eligible-problem",
            "first",
            &[TestCase {
                input: "1".into(),
                expected: "1".into(),
            }],
        )
        .unwrap();
    for actor in [&teacher, &admin, &outsider] {
        store
            .set_legacy_problem_grant("eligible-problem", "first", actor.id(), true)
            .unwrap();
    }
    let problems = [ContestProblem {
        problem_id: "eligible-problem",
        revision: "first",
    }];
    let definition = |contest_id| ContestDefinition {
        contest_id,
        starts_at: now - 60,
        ends_at: now + 3600,
        freeze_at: None,
        problems: &problems,
    };
    let invitations = [invite.id()];
    let restricted = |roster| ContestEligibility::Restricted {
        roster: Some(roster),
        invited_students: &invitations,
    };
    let class_policy = restricted(ContestRosterAudience::Class(&grade, ClassLabel::Numeric(1)));
    let grade_policy = restricted(ContestRosterAudience::Grade(&grade));
    let school_policy = restricted(ContestRosterAudience::School {
        school_id: "school",
        academic_year: 2026,
    });
    let options = ContestOptions::default();

    for ineligible in ["unprovisioned-student", disabled.id(), outsider.id()] {
        assert!(store
            .publish_contest_with_eligibility(
                &teacher,
                definition("invalid-invite"),
                options,
                ContestEligibility::Restricted {
                    roster: Some(ContestRosterAudience::Class(&grade, ClassLabel::Numeric(1))),
                    invited_students: &[invite.id(), ineligible],
                },
            )
            .is_err());
        assert!(store
            .contest_info(&teacher, "invalid-invite")
            .unwrap()
            .is_none());
    }

    assert!(store
        .publish_contest_with_eligibility(&outsider, definition("class"), options, class_policy)
        .is_err());
    assert!(store.contest_info(&outsider, "class").unwrap().is_none());
    assert!(store
        .publish_contest_with_eligibility(&teacher, definition("grade"), options, grade_policy)
        .is_err());
    assert!(store
        .publish_contest_with_eligibility(&teacher, definition("school"), options, school_policy)
        .is_err());
    store
        .publish_contest_with_eligibility(&teacher, definition("class"), options, class_policy)
        .unwrap();
    store
        .publish_contest_with_eligibility(&admin, definition("grade"), options, grade_policy)
        .unwrap();
    store
        .publish_contest_with_eligibility(&admin, definition("school"), options, school_policy)
        .unwrap();
    teaching
        .initialize_roster(
            &admin,
            &RosterScope {
                grade: Grade::G11,
                ..grade.clone()
            },
            vec![ClassRoster {
                label: ClassLabel::Academic(1),
                students: vec![older_student.id().into()],
                teachers: vec![teacher.id().into()],
            }],
        )
        .unwrap();
    teaching
        .initialize_roster(
            &admin,
            &RosterScope {
                academic_year: 2027,
                ..grade.clone()
            },
            vec![class(1, newcomer.id(), teacher.id())],
        )
        .unwrap();
    store
        .publish_contest_with_eligibility(&admin, definition("school"), options, school_policy)
        .unwrap();
    store
        .publish_contest_with_eligibility(&admin, definition("new-school"), options, school_policy)
        .unwrap();
    let restricted_problem = [ContestProblem {
        problem_id: "private-problem",
        revision: "first",
    }];
    let invited_scope = SubmissionContext::Contest {
        contest_id: "invited".into(),
    };
    store
        .save_problem_draft(
            &teacher,
            PublicProblem {
                problem_id: "private-problem",
                revision: "first",
                title: "Private problem",
                statement: "Print the input.",
                difficulty: Difficulty::Basic,
                tags: &[],
                samples: &[],
            },
            &[TestCase {
                input: "private".into(),
                expected: "private".into(),
            }],
        )
        .unwrap();
    store
        .publish_problem_draft(
            &teacher,
            "private-problem",
            "first",
            ProblemPublication::Scoped,
        )
        .unwrap();
    store
        .publish_contest_with_eligibility(
            &teacher,
            ContestDefinition {
                problems: &restricted_problem,
                ..definition("invited")
            },
            options,
            ContestEligibility::Restricted {
                roster: None,
                invited_students: &invitations,
            },
        )
        .unwrap();
    store.publish_contest(&teacher, definition("open")).unwrap();

    assert!(store
        .publish_contest(&teacher, definition("class"))
        .is_err());
    store
        .publish_contest_with_eligibility(
            &teacher,
            definition("class"),
            options,
            ContestEligibility::Restricted {
                roster: Some(ContestRosterAudience::Class(&grade, ClassLabel::Numeric(1))),
                invited_students: &[invite.id(), invite.id()],
            },
        )
        .unwrap();

    let eligible = |store: &mut Store, viewer, contest| {
        store
            .contest_info(viewer, contest)
            .unwrap()
            .unwrap()
            .registration_eligible
    };
    assert!(eligible(&mut store, &member, "class"));
    assert!(eligible(&mut store, &invite, "class"));
    assert!(!eligible(&mut store, &peer, "class"));
    assert!(!eligible(&mut store, &teacher, "class"));
    assert!(eligible(&mut store, &peer, "grade"));
    assert!(eligible(&mut store, &peer, "school"));
    assert!(!eligible(&mut store, &older_student, "school"));
    assert!(!eligible(&mut store, &older_student, "grade"));
    assert!(eligible(&mut store, &older_student, "new-school"));
    assert!(!eligible(&mut store, &newcomer, "new-school"));
    assert!(!eligible(&mut store, &newcomer, "school"));
    assert!(eligible(&mut store, &invite, "invited"));
    assert!(!eligible(&mut store, &member, "invited"));
    assert!(eligible(&mut store, &newcomer, "open"));
    let listing = serde_json::to_string(&store.contests(&peer, None, 100).unwrap()).unwrap();
    for private_id in [member.id(), invite.id(), newcomer.id()] {
        assert!(!listing.contains(private_id));
    }

    store.set_school_admins("school", &[]).unwrap();
    assert!(eligible(&mut store, &member, "class"));
    assert!(eligible(&mut store, &peer, "school"));
    assert!(store.register_contest(&peer, "class").is_err());
    assert!(db.execute(
        "INSERT INTO public.codenexus_v2_contest_registrations (contest_id, learner_id) VALUES ('class', $1)",
        &[&peer.id()],
    ).is_err());
    let contest_problem = AuthorizedProblem::new(
        "eligible-problem".into(),
        "first".into(),
        SubmissionContext::Contest {
            contest_id: "class".into(),
        },
        [Language::Python3],
        [],
    )
    .unwrap();
    let job = |principal, id: &str| {
        submit(
            principal,
            &contest_problem,
            JobReceipt::new(id.into(), now).unwrap(),
            Language::Python3,
            "print(input())".into(),
        )
        .unwrap()
    };
    assert!(store
        .enqueue_contest(&peer, &job(&peer, "denied-job"))
        .is_err());
    assert!(store
        .enqueue_contest(&member, &job(&member, "member-job"))
        .is_err());
    store.register_contest(&member, "class").unwrap();
    store.register_contest(&member, "class").unwrap();
    store
        .enqueue_contest(&member, &job(&member, "member-job"))
        .unwrap();
    store.register_contest(&invite, "class").unwrap();
    store.register_contest(&newcomer, "open").unwrap();

    store.register_contest(&invite, "invited").unwrap();
    assert!(store
        .scoped_problem(&invite, &invited_scope, "private-problem")
        .unwrap()
        .is_some());
    assert_eq!(
        store
            .contest_scoreboard(&teacher, "class")
            .unwrap()
            .unwrap()
            .rows
            .len(),
        2
    );

    // Load the pre-upgrade snapshot shape. It recorded learner IDs only.
    db.batch_execute(
        "ALTER TABLE public.codenexus_v2_contest_eligible_students DROP COLUMN invitation_pending;",
    )
    .unwrap();
    store.init().unwrap();
    assert!(eligible(&mut store, &member, "class"));
    assert!(eligible(&mut store, &newcomer, "open"));
    let pending = store.contest_info(&invite, "class").unwrap().unwrap();
    assert!(!pending.registration_eligible && !pending.registered);
    assert_eq!(
        store
            .pending_contest_invitations(&teacher, "class")
            .unwrap(),
        [invite.id()]
    );
    assert!(store
        .pending_contest_invitations(&outsider, "class")
        .unwrap()
        .is_empty());
    assert!(store.register_contest(&invite, "class").is_err());
    assert!(store
        .enqueue_contest(&invite, &job(&invite, "pending-job"))
        .is_err());
    assert!(store.contest_problems(&invite, "class").unwrap().is_empty());
    assert!(store
        .scoped_problem(&invite, &invited_scope, "private-problem")
        .unwrap()
        .is_none());
    assert!(store
        .contest_scoreboard(&invite, "class")
        .unwrap()
        .is_none());
    assert_eq!(
        store
            .contest_scoreboard(&teacher, "class")
            .unwrap()
            .unwrap()
            .rows
            .len(),
        1
    );
    let boards = store
        .contest_scoreboard_batch("class", &[&invite, &member])
        .unwrap();
    assert!(boards[0].is_none() && boards[1].is_some());
    assert!(store
        .confirm_contest_invitation(&outsider, "class", invite.id())
        .is_err());
    assert!(store
        .confirm_contest_invitation(&teacher, "class", member.id())
        .is_err());
    store.set_account_enabled(invite.id(), false).unwrap();
    assert!(store
        .confirm_contest_invitation(&teacher, "class", invite.id())
        .is_err());
    store.set_account_enabled(invite.id(), true).unwrap();
    store
        .confirm_contest_invitation(&teacher, "class", invite.id())
        .unwrap();
    store
        .confirm_contest_invitation(&teacher, "class", invite.id())
        .unwrap();
    store.init().unwrap();
    let restored = store.contest_info(&invite, "class").unwrap().unwrap();
    assert!(restored.registration_eligible && restored.registered);
    assert!(store
        .pending_contest_invitations(&teacher, "class")
        .unwrap()
        .is_empty());
    assert!(!eligible(&mut store, &invite, "invited"));
    store
        .confirm_contest_invitation(&teacher, "invited", invite.id())
        .unwrap();
    assert!(store
        .scoped_problem(&invite, &invited_scope, "private-problem")
        .unwrap()
        .is_some());
    assert_eq!(store.contest_problems(&invite, "class").unwrap().len(), 1);
    assert_eq!(
        store
            .contest_scoreboard(&invite, "class")
            .unwrap()
            .unwrap()
            .rows
            .len(),
        2
    );
}
