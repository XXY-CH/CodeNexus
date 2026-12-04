use super::*;
use codenexus_core::runtime::store::{ContestFormat, ContestScoreboard};

// Each tuple is (learner, shared rank, full solves, sum of per-problem bests).
fn totals(board: &ContestScoreboard) -> Vec<(&str, i64, i64, i64)> {
    board
        .rows
        .iter()
        .map(|r| {
            (
                r.learner_id.as_str(),
                r.rank,
                r.solved,
                r.total_basis_points.unwrap(),
            )
        })
        .collect()
}

#[test]
#[ignore = "requires a dedicated empty PostgreSQL database"]
fn ioi_best_scores_freeze_rejudge_and_upsolving() {
    let url = std::env::var("CODENEXUS_TEST_DATABASE_URL").unwrap();
    let mut store = Store::connect(&url).unwrap();
    store.init().unwrap();
    let mut db = Client::connect(&url, NoTls).unwrap();
    let now: i64 = db
        .query_one(
            "SELECT floor(extract(epoch FROM statement_timestamp()))::bigint",
            &[],
        )
        .unwrap()
        .get(0);
    let password = "ioi test password";
    let hash = hash_password(password).unwrap();
    let principal = |id, role| {
        login(
            &AccountRecord {
                id,
                role,
                enabled: true,
                password_hash: &hash,
            },
            password,
        )
        .unwrap()
    };
    let host = principal("ioi-host", "teacher");
    store
        .create_account(host.id(), host.role(), password)
        .unwrap();
    let student = principal("Amy", "student");
    let problems = ["ioi-a", "ioi-b"].map(|problem_id| ContestProblem {
        problem_id,
        revision: "v1",
    });
    for p in &problems {
        store
            .publish(
                p.problem_id,
                p.revision,
                &[TestCase {
                    input: "".into(),
                    expected: "x".into(),
                }],
            )
            .unwrap();
        store
            .set_legacy_problem_grant(p.problem_id, p.revision, host.id(), true)
            .unwrap();
    }
    let definition = || ContestDefinition {
        contest_id: "ioi",
        starts_at: now - 600,
        ends_at: now + 300,
        freeze_at: Some(now - 100),
        problems: &problems,
    };
    let options = ContestOptions {
        format: ContestFormat::Ioi,
        ..Default::default()
    };
    store
        .publish_contest_with_options(&host, definition(), options)
        .unwrap();
    assert!(store.publish_contest(&host, definition()).is_err());
    assert_eq!(
        store
            .contest_info(&student, "ioi")
            .unwrap()
            .unwrap()
            .rules
            .format,
        "IOI"
    );
    for p in [
        &student,
        &principal("Bo", "student"),
        &principal("Cy", "student"),
    ] {
        store.register_contest(p, "ioi").unwrap();
    }
    // Pin exact receipt times around the freeze; scores match real Python and C++ task rows.
    let mut receipt = |id: &str,
                       learner: &str,
                       problem: &str,
                       delta: i64,
                       official: bool,
                       result: Option<&str>,
                       partial: Option<i16>| {
        let language = if learner == "Bo" { "cpp" } else { "python3" };
        let at = now + delta;
        db.execute("INSERT INTO public.codenexus_v2_submissions
            (id,learner_id,problem_id,revision,received_at,source,language,contest_id,contest_official,contest_received_at_us)
            VALUES ($1,$2,$3,'v1',$4,'x'::bytea,$5,'ioi',$6,$7)",&[&id,&learner,&problem,&at,&language,&official,&(at*1_000_000)]).unwrap();
        let table = if language == "cpp" {
            "public.codenexus_v2_cpp_tasks"
        } else {
            "public.codenexus_v2_tasks"
        };
        db.execute(&format!("INSERT INTO {table}(submission_id,attempt,result,partial_score) VALUES($1,$2,to_jsonb($3::text),$4)"), &[&id,&i64::from(result.is_some()),&result,&partial]).unwrap();
    };
    receipt(
        "i1",
        "Amy",
        "ioi-a",
        -200,
        true,
        Some("wrong_answer"),
        Some(7500),
    );
    receipt(
        "i2",
        "Amy",
        "ioi-a",
        -150,
        true,
        Some("wrong_answer"),
        Some(1000),
    );
    receipt(
        "i3",
        "Amy",
        "ioi-b",
        -140,
        true,
        Some("wrong_answer"),
        Some(2500),
    );
    receipt("i4", "Bo", "ioi-a", -120, true, Some("accepted"), None);
    receipt("i5", "Amy", "ioi-b", -100, true, Some("accepted"), None); // exact boundary is hidden
    receipt("i6", "Cy", "ioi-a", -250, true, Some("system_error"), None);
    receipt("i7", "Cy", "ioi-b", -130, true, None, None);
    let frozen = store.contest_scoreboard(&student, "ioi").unwrap().unwrap();
    assert!(frozen.frozen);
    assert_eq!(
        totals(&frozen),
        [("Amy", 1, 0, 10000), ("Bo", 1, 1, 10000), ("Cy", 3, 0, 0)]
    );
    assert_eq!(
        frozen.rows[0].problem_basis_points.as_ref().unwrap()["ioi-a"],
        7500
    );
    assert!(frozen.rows[2]
        .problem_basis_points
        .as_ref()
        .unwrap()
        .is_empty());
    let live = store.contest_scoreboard(&host, "ioi").unwrap().unwrap();
    assert_eq!(
        totals(&live),
        [("Amy", 1, 1, 17500), ("Bo", 2, 1, 10000), ("Cy", 3, 0, 0)]
    );
    // Official scores with the same verdict can change after adjudication.
    db.execute(
        "UPDATE public.codenexus_v2_tasks SET partial_score=7000 WHERE submission_id='i1'",
        &[],
    )
    .unwrap();
    let boards = store
        .contest_scoreboard_batch("ioi", &[&student, &host])
        .unwrap();
    assert_eq!(totals(boards[0].as_ref().unwrap())[0], ("Bo", 1, 1, 10000));
    assert_eq!(totals(boards[1].as_ref().unwrap())[0], ("Amy", 1, 1, 17000));
    db.execute(
        "UPDATE public.codenexus_v2_contests SET ends_at=$1 WHERE contest_id='ioi'",
        &[&(now - 30)],
    )
    .unwrap();
    store.unfreeze_contest(&host, "ioi").unwrap();
    let final_board = store.contest_scoreboard(&student, "ioi").unwrap().unwrap();
    assert!(!final_board.frozen);
    assert_eq!(
        totals(&final_board),
        [("Amy", 1, 1, 17000), ("Bo", 2, 1, 10000), ("Cy", 3, 0, 0)]
    );
    // Force recalculation in a fresh connection after a successful upsolve.
    db.batch_execute("INSERT INTO public.codenexus_v2_submissions(id,learner_id,problem_id,revision,received_at,source,contest_id,contest_official,contest_received_at_us)
        SELECT 'i-upsolve','Cy','ioi-a','v1',ends_at+1,'x'::bytea,contest_id,false,(ends_at+1)*1000000 FROM public.codenexus_v2_contests WHERE contest_id='ioi';
        INSERT INTO public.codenexus_v2_tasks(submission_id,attempt,result) VALUES ('i-upsolve',1,to_jsonb('accepted'::text));").unwrap();
    let mut reader = Store::connect(&url).unwrap();
    assert_eq!(
        reader.contest_scoreboard(&student, "ioi").unwrap().unwrap(),
        final_board
    );
}
