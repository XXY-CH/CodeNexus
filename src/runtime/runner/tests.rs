use std::process::Command;
use std::sync::atomic::Ordering;
use std::sync::Arc;
use std::thread;

use super::*;

#[test]
fn revision_time_policy_resolves_once_within_existing_deadlines() {
    let base = ExecutionLimits::new(1000, 128).unwrap();
    assert_eq!(base.for_language(Language::Python3), base);
    assert!(base.language_times().is_none());
    assert_eq!(
        serde_json::to_value(base).unwrap(),
        serde_json::json!({"time_ms": 1000, "memory_mib": 128})
    );
    let timed = base.with_time_policy(TimePolicy::LanguageV1);
    let times = timed.language_times().unwrap();
    assert_eq!(times.len(), 9);
    for (language, expected) in [
        (Language::Cpp, 1000),
        (Language::Cpp20, 1000),
        (Language::C11, 1000),
        (Language::Rust, 1000),
        (Language::Go, 1000),
        (Language::NodeJs, 1540),
        (Language::Java, 3015),
        (Language::PyPy3, 4010),
        (Language::Python3, 7005),
    ] {
        let resolved = timed.for_language(language);
        assert_eq!(times[language.as_str()], expected);
        assert_eq!(resolved.time_ms(), expected);
        assert_eq!(resolved.memory_mib(), 128);
        assert_eq!(resolved.for_language(language), resolved);
    }
    let odd = ExecutionLimits::new(51, 16)
        .unwrap()
        .with_time_policy(TimePolicy::LanguageV1);
    assert_eq!(odd.for_language(Language::NodeJs).time_ms(), 117);
    let max = ExecutionLimits::new(10_000, 512)
        .unwrap()
        .with_time_policy(TimePolicy::LanguageV1);
    assert!(max
        .language_times()
        .unwrap()
        .values()
        .all(|time| *time == 10_000));
}

#[test]
fn batch_metrics_require_matching_exit_and_complete_final_record() {
    let fake = b"\nCODENEXUS_BATCH_V1=999,999\n";
    for status in [0, 42, 44, 124] {
        let mut stderr = fake.to_vec();
        let (_, unmeasured) = batch_exit(Some(status), &mut stderr);
        assert_eq!(unmeasured.learner_wall_ms, None);
        stderr.extend_from_slice(b"\nCODENEXUS_PEAK_BYTES=123\n");
        let (code, old) = batch_exit(Some(status + 90), &mut stderr);
        assert_eq!(code, Some(status));
        assert_eq!(old.peak_memory_bytes, Some(123));
        assert_eq!(old.learner_wall_ms, None);
        stderr.extend_from_slice(b"\nCODENEXUS_BATCH_V1=17,321\n");
        assert!(is_normal_learner_exit(Some(status + 60)));
        let (code, measured) = batch_exit(Some(status + 60), &mut stderr);
        assert_eq!(code, Some(status));
        assert_eq!(measured.learner_wall_ms, Some(17));
        assert_eq!(measured.peak_memory_bytes, Some(321));
        assert_eq!(measured.cpu_time_us, None);
        assert_eq!(stderr, fake);
        stderr.extend_from_slice(b"\nCODENEXUS_BATCH_V2=23,654,14800\n");
        let (code, v2) = batch_exit(Some(status + 60), &mut stderr);
        assert_eq!(code, Some(status));
        assert_eq!(v2.learner_wall_ms, Some(23));
        assert_eq!(v2.peak_memory_bytes, Some(654));
        assert_eq!(v2.cpu_time_us, Some(14800));
        assert_eq!(stderr, fake);
    }
    for bad in ["1,2", "-1,2\n", "4294967296,2\n", "1,2,3\n", "1,\n"] {
        let mut stderr = format!("\nCODENEXUS_BATCH_V1={bad}").into_bytes();
        let (_, metrics) = batch_exit(Some(60), &mut stderr);
        assert_eq!(metrics.learner_wall_ms, None);
        assert_eq!(metrics.peak_memory_bytes, None);
    }
    for bad_v2 in ["1,2\n", "1,2,-3\n", "1,2,3,4\n", "1,2,\n"] {
        let mut stderr = format!("\nCODENEXUS_BATCH_V2={bad_v2}").into_bytes();
        let (_, metrics) = batch_exit(Some(60), &mut stderr);
        assert_eq!(metrics.learner_wall_ms, None);
        assert_eq!(metrics.peak_memory_bytes, None);
        assert_eq!(metrics.cpu_time_us, None);
    }
    let mut stderr = b"\nCODENEXUS_BATCH_V1=0,0\n".to_vec();
    let (_, metrics) = batch_exit(Some(60), &mut stderr);
    assert_eq!(metrics.learner_wall_ms, Some(0));
    assert_eq!(metrics.peak_memory_bytes, None);
    assert_eq!(metrics.cpu_time_us, None);
    let mut stderr = b"\nCODENEXUS_BATCH_V2=0,0,0\n".to_vec();
    let (_, metrics) = batch_exit(Some(60), &mut stderr);
    assert_eq!(metrics.learner_wall_ms, Some(0));
    assert_eq!(metrics.peak_memory_bytes, None);
    assert_eq!(metrics.cpu_time_us, None);
}

#[test]
#[ignore = "requires Docker and the Python Alpine image on Linux cgroups v2"]
fn docker_dual_limits_and_cpu_accounting() {
    let image = std::env::var("CODENEXUS_PYTHON_IMAGE")
        .unwrap_or_else(|_| "public.ecr.aws/docker/library/python:3.12-alpine".into());
    let limits = ExecutionLimits::new(250, 128).unwrap();
    let case = TestCase {
        input: String::new(),
        expected: "7\n".into(),
    };
    let mut metrics = CaseMetrics::default();
    // 600ms sleep stays well below 250ms CPU budget and 1250ms wall safeguard.
    let verdict = judge_case_measured(
        &image,
        LearnerProgram::Python("import time; time.sleep(0.6); print(7)"),
        &case,
        limits,
        None,
        &mut metrics,
    )
    .unwrap();
    assert_eq!(verdict, RunResult::Accepted);
    assert!(metrics.learner_wall_ms.is_some_and(|w| w >= 590));
    assert!(metrics.cpu_time_us.is_some_and(|c| c > 0 && c < 250_000));

    // 600ms CPU burn hits the 250ms CPU limit well before the 1250ms wall safeguard.
    let mut cpu_metrics = CaseMetrics::default();
    let verdict = judge_case_measured(
        &image,
        LearnerProgram::Python(
            "import time\nend = time.process_time() + 0.6\nwhile time.process_time() < end: pass\nprint(7)",
        ),
        &case,
        limits,
        None,
        &mut cpu_metrics,
    )
    .unwrap();
    assert_eq!(verdict, RunResult::TimeLimitExceeded);
    assert!(cpu_metrics.cpu_time_us.is_some_and(|c| c >= 250_000));
    assert!(cpu_metrics.learner_wall_ms.is_some_and(|w| w < 1200));

    // 3s sleep triggers the 1250ms wall safeguard while CPU stays tiny.
    let mut wall_metrics = CaseMetrics::default();
    let verdict = judge_case_measured(
        &image,
        LearnerProgram::Python("import time; time.sleep(3.0); print(7)"),
        &case,
        limits,
        None,
        &mut wall_metrics,
    )
    .unwrap();
    assert_eq!(verdict, RunResult::TimeLimitExceeded);
    assert!(wall_metrics.cpu_time_us.is_some_and(|c| c < 250_000));
    assert!(wall_metrics
        .learner_wall_ms
        .is_some_and(|w| (1200..2000).contains(&w)));
}

#[test]
#[ignore = "requires Docker and the Python Alpine image on Linux cgroups v2"]
fn docker_calibration() {
    let image = std::env::var("CODENEXUS_PYTHON_IMAGE")
        .unwrap_or_else(|_| "public.ecr.aws/docker/library/python:3.12-alpine".into());
    let limits = ExecutionLimits::new(250, 128).unwrap();
    let source = "import time\nend = time.process_time_ns() + int(input()) * 1_000_000\nwhile time.process_time_ns() < end:\n    pass\nprint('ok')\n";
    let n = 20usize;
    for (label, target_ms, expected) in [
        ("0.8x", 200, RunResult::Accepted),
        ("1.2x", 300, RunResult::TimeLimitExceeded),
    ] {
        let mut ok = 0usize;
        let mut tle = 0usize;
        let mut cpus = Vec::with_capacity(n);
        let mut walls = Vec::with_capacity(n);
        for _ in 0..n {
            let mut metrics = CaseMetrics::default();
            let case = TestCase {
                input: format!("{target_ms}\n"),
                expected: "ok\n".into(),
            };
            let verdict = judge_case_measured(
                &image,
                LearnerProgram::Python(source),
                &case,
                limits,
                None,
                &mut metrics,
            )
            .unwrap();
            match verdict {
                RunResult::Accepted => ok += 1,
                RunResult::TimeLimitExceeded => tle += 1,
                other => panic!("unexpected Docker calibration verdict: {other:?}"),
            }
            cpus.push(metrics.cpu_time_us.expect("cpu_time_us required"));
            walls.push(metrics.learner_wall_ms.expect("learner_wall_ms required"));
        }
        cpus.sort_unstable();
        walls.sort_unstable();
        let p95 = (n * 95).div_ceil(100).saturating_sub(1);
        eprintln!(
            "docker_calibration {label} ({target_ms}ms / 250ms): ok={ok}/{n} tle={tle}/{n} cpu_p95={}us wall_p95={}ms",
            cpus[p95], walls[p95]
        );
        if expected == RunResult::Accepted {
            assert_eq!(ok, n, "0.8x reference solution must have 0 false TLE");
        } else {
            assert_eq!(tle, n, "1.2x over-limit solution must have 0 false AC");
        }
    }
}

#[test]
#[ignore = "requires Docker and the Python Alpine image"]
fn python_batch_measures_wall_inside_container() {
    let image = std::env::var("CODENEXUS_PYTHON_IMAGE")
        .unwrap_or_else(|_| "public.ecr.aws/docker/library/python:3.12-alpine".into());
    let mut metrics = CaseMetrics::default();
    let case = TestCase {
        input: String::new(),
        expected: String::new(),
    };
    for (source, expected) in [
        (
            "import sys,time\nprint('\\nCODENEXUS_BATCH_V1=1,1',file=sys.stderr)\ntime.sleep(.08)",
            RunResult::Accepted,
        ),
        ("raise ValueError()", RunResult::RuntimeError),
        ("while True: pass", RunResult::TimeLimitExceeded),
        ("if", RunResult::CompilationError),
    ] {
        let verdict = judge_case_measured(
            &image,
            LearnerProgram::Python(source),
            &case,
            ExecutionLimits::new(500, 128).unwrap(),
            None,
            &mut metrics,
        )
        .unwrap();
        assert_eq!(verdict, expected);
        if verdict == RunResult::CompilationError {
            assert_eq!(metrics.learner_wall_ms, None);
            assert_eq!(metrics.elapsed_ms, None);
            assert_eq!(metrics.peak_memory_bytes, None);
            continue;
        }
        let wall = metrics.learner_wall_ms.unwrap();
        let elapsed = metrics.elapsed_ms.unwrap();
        eprintln!("{verdict:?} learner={wall}ms elapsed={elapsed}ms");
        assert!(wall < elapsed);
        if verdict == RunResult::Accepted {
            assert!(wall >= 79);
        }
    }
}

#[test]
fn output_matches_normalizes_trailing_spaces_and_blank_lines() {
    assert!(output_matches(b"1 2  \r\n3\t\n\n", "1 2\n3\n"));
    assert!(!output_matches(b"1  2\n", "1 2\n"));
    assert!(!output_matches(b" 1 2\n", "1 2\n"));
}

#[test]
fn docker_sandbox_enforces_isolation_and_resource_hardening_flags() {
    let args = docker_base_args(
        "codenexus-judge-test",
        &[
            "--memory=128m",
            "--memory-swap=128m",
            RUN_FSIZE_LIMIT,
            "--tmpfs=/tmp:rw,noexec,nosuid,nodev,size=16m",
        ],
    );
    for required in [
        "--rm",
        "--pull=never",
        "--network=none",
        "--ipc=none",
        "--read-only",
        "--user=65534:65534",
        "--cap-drop=ALL",
        "--security-opt=no-new-privileges:true",
        "--pids-limit=32",
        "--ulimit=nofile=64:64",
        "--ulimit=core=0:0",
        RUN_FSIZE_LIMIT,
        "--memory=128m",
        "--memory-swap=128m",
        "--log-driver=none",
    ] {
        assert!(
            args.iter().any(|arg| arg == required),
            "missing required sandbox flag: {required}"
        );
    }
    assert!(args.iter().any(|arg| arg == "HTTP_PROXY="));
    assert!(args.iter().any(|arg| arg == "HTTPS_PROXY="));
}

#[test]
fn image_validators_reject_flag_injection_and_malformed_digests() {
    let digest = "0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef";
    assert!(validate_docker_image("public.ecr.aws/docker/library/python:3.12-alpine").is_ok());
    assert!(validate_docker_image("").is_err());
    assert!(validate_docker_image("--privileged").is_err());
    assert!(validate_docker_image("python:3.12 --privileged").is_err());
    assert!(validate_docker_image("python:3.12\n--privileged").is_err());

    assert!(validate_cpp_image(&format!("sha256:{digest}")).is_ok());
    assert!(validate_cpp_image(&format!("gcc@sha256:{digest}")).is_ok());
    assert!(validate_cpp_image(&format!(
        "public.ecr.aws/docker/library/gcc@sha256:{digest}"
    ))
    .is_ok());
    // Reject unpinned, flag-like, or empty-repo digest references.
    assert!(validate_cpp_image("gcc:14").is_err());
    assert!(validate_cpp_image(&format!("@sha256:{digest}")).is_err());
    assert!(validate_cpp_image(&format!("-bad@sha256:{digest}")).is_err());
    assert!(validate_cpp_image(&format!("bad name@sha256:{digest}")).is_err());
    assert!(validate_cpp_image(&format!("a@b@sha256:{digest}")).is_err());
}

#[test]
fn cpp_compile_script_enforces_compiler_bomb_caps() {
    for flag in [
        "-ftemplate-depth=",
        "-fconstexpr-depth=",
        "-fconstexpr-ops-limit=",
        "-fmax-errors=",
    ] {
        assert!(
            CPP_COMPILE.contains(flag),
            "CPP_COMPILE missing bomb protection flag: {flag}"
        );
    }
}

#[test]
fn compile_budget_reserves_cleanup_and_does_not_expand_to_docker_minimum() {
    let budget = CompileBudget::new(15, Duration::from_secs(15));
    assert_eq!(budget.container, Duration::from_secs(30));
    let maximum = CompileBudget::new(u64::MAX, Duration::from_secs(60));
    assert_eq!(maximum.compiler, Duration::from_secs(30));
    assert_eq!(maximum.container, Duration::from_secs(35));
    let minimum = CompileBudget::new(0, Duration::from_secs(5));
    assert_eq!(minimum.compiler, Duration::from_secs(1));
    assert_eq!(minimum.container, Duration::from_secs(6));
    let pool = DockerSlotPool::new(1);
    let _occupied = pool.acquire();
    assert!(pool.acquire_with_timeout(Duration::ZERO).is_err());
}

#[test]
fn compiler_timeout_argument_reaches_shell_and_preserves_warning() {
    let mut command = Command::new("sh");
    command.args(["-c", r#"echo "warning: budget=$1" >&2; exit 124"#]);
    let (verdict, stderr) = compile_shell_artifact(&mut command, "test", "", 1024, "C++")
        .unwrap()
        .unwrap_err();
    assert_eq!(verdict, RunResult::CompilationError);
    let seconds = CompileBudget::configured().compiler.as_secs();
    assert_eq!(
        String::from_utf8(stderr).unwrap(),
        format!(
            "C++ compilation timed out (compiler limit: {seconds}s).\nwarning: budget={seconds}\n"
        )
    );
}

#[test]
fn compiler_failures_produce_source_only_diagnostics_without_retry() {
    let budget = CompileBudget::new(7, Duration::from_secs(5));
    let exit = |code: i32, stderr: &[u8]| {
        let status = Command::new("sh")
            .args(["-c", &format!("exit {code}")])
            .status()
            .unwrap();
        CommandResult::Exited(status, Vec::new(), stderr.to_vec())
    };
    for (result, expected) in [
        (exit(124, b""), "compilation timed out (compiler limit: 7s)"),
        (exit(124, b"warning"), "7s).\nwarning"),
        (
            CommandResult::Timeout,
            "compilation timed out (container limit: 12s)",
        ),
        (exit(43, b"  "), "failed without compiler diagnostics"),
        (exit(43, b"syntax error"), "syntax error"),
    ] {
        let (verdict, stderr) = compile_result(result, "Rust", budget).unwrap().unwrap_err();
        assert_eq!(verdict, RunResult::CompilationError);
        let diagnostic = diagnostics::from_stderr(&stderr).unwrap();
        assert!(diagnostic.preview().text.contains(expected));
    }
    assert!(!is_transient_docker_error(&Ok(exit(124, b""))));
    assert!(!is_transient_docker_error(&Ok(CommandResult::Timeout)));
    assert!(compile_result(exit(125, b""), "Rust", budget).is_err());
}

#[test]
fn multi_language_compile_scripts_enforce_timeouts_and_exit_codes() {
    for (name, script) in [
        ("CPP_COMPILE", CPP_COMPILE),
        ("CPP20_COMPILE", CPP20_COMPILE),
        ("C11_COMPILE", C11_COMPILE),
        ("RUST_COMPILE", RUST_COMPILE),
        ("GO_COMPILE", GO_COMPILE),
        ("JAVA_COMPILE", JAVA_COMPILE),
    ] {
        assert!(
            script.contains("KILL \"$1\""),
            "{name} missing timeout argument"
        );
        assert!(script.contains("exit 43"), "{name} missing CE exit code 43");
        assert!(
            script.contains("124|137) exit 124"),
            "{name} missing compiler timeout exit code 124"
        );
    }
    assert!(GO_COMPILE.contains("CGO_ENABLED=0"));
    assert!(JAVA_COMPILE.contains("javac"));
    assert!(JAVA_RUN.contains("oom_kill"));
    assert!(C11_COMPILE.contains("-std=c11"));
    assert!(CPP20_COMPILE.contains("-std=c++20"));
    assert!(NODE_RUN.contains("CODENEXUS_IO_FILENAME"));
    assert!(LEARNER_SUPERVISOR.contains("CODENEXUS_IO_FILENAME"));
}

#[test]
fn stale_container_selector_protects_fresh_active_containers() {
    let output = "\
codenexus-judge-aaaa\t1000\trunning
codenexus-judge-bbbb\t1950\trunning
codenexus-judge-cccc\t1999\texited
codenexus-judge-dddd\t1999\tdead
codenexus-judge-eeee\t1999\tcreated
codenexus-judge-ffff\t1880\tcreated
codenexus-judge-gggg\t\tcreated
unrelated-postgres\t100\texited
";
    let stale = select_stale_containers(output, 2000, 120);
    assert_eq!(
        stale,
        vec![
            "codenexus-judge-aaaa",
            "codenexus-judge-cccc",
            "codenexus-judge-dddd",
            "codenexus-judge-ffff",
        ]
    );
}

#[test]
fn docker_slot_pool_bounds_parallel_concurrency() {
    use std::sync::atomic::AtomicUsize;
    let pool = Arc::new(DockerSlotPool::new(4));
    let in_flight = Arc::new(AtomicUsize::new(0));
    let peak = Arc::new(AtomicUsize::new(0));
    let mut handles = Vec::new();
    for _ in 0..16 {
        let pool = Arc::clone(&pool);
        let in_flight = Arc::clone(&in_flight);
        let peak = Arc::clone(&peak);
        handles.push(thread::spawn(move || {
            let _guard = pool.acquire();
            let cur = in_flight.fetch_add(1, Ordering::SeqCst) + 1;
            peak.fetch_max(cur, Ordering::SeqCst);
            thread::sleep(Duration::from_millis(8));
            in_flight.fetch_sub(1, Ordering::SeqCst);
        }));
    }
    for h in handles {
        h.join().unwrap();
    }
    assert!(peak.load(Ordering::SeqCst) <= 4);
    assert_eq!(pool.active_count(), 0);
}

#[test]
fn answer_only_extractor_supports_single_json_and_delimited_cases() {
    assert_eq!(
        extract_answer_for_case("42\n", 0, 1).as_deref(),
        Some("42\n")
    );
    let json_arr = r#"["10", "20", 30]"#;
    assert_eq!(
        extract_answer_for_case(json_arr, 1, 3).as_deref(),
        Some("20")
    );
    assert_eq!(
        extract_answer_for_case(json_arr, 2, 3).as_deref(),
        Some("30")
    );
    let blocks = "=== CASE 1 ===\nalpha\n=== CASE 2 ===\nbeta\ngamma\n";
    assert_eq!(
        extract_answer_for_case(blocks, 0, 2).as_deref(),
        Some("alpha")
    );
    assert_eq!(
        extract_answer_for_case(blocks, 1, 2).as_deref(),
        Some("beta\ngamma")
    );
    assert_eq!(extract_answer_for_case(blocks, 2, 3), None);
}
