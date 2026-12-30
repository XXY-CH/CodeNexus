//! Core Intelligent Teaching & Variant Matching (E1, E2, E4).
//! Learning recommendations (E3) and growth portfolios (E5) live exclusively in `codenexus-learning`.

use std::collections::{BTreeMap, BTreeSet};

use serde::Serialize;
use serde_json::Value;

use super::catalog::problem_similarity::SavedReference;
use super::judge_details::{CaseState, JudgeAttemptDetails};
use super::{Result, Store};
use crate::identity::{Principal, Role};
use crate::progression::Difficulty;
use crate::similarity::{compare_problems, Language as SimLanguage, ReferenceSolution};
use codenexus_analysis::plagiarism::compare_token_shingles;

const MAX_CLUSTER_STUDENTS: usize = 200;
const MAX_EXCERPT_CHARS: usize = 520;
const AST_CLUSTER_THRESHOLD: f64 = 0.55;

#[derive(Debug)]
pub enum IntelligenceError {
    Forbidden,
    NotFound,
    InvalidInput(&'static str),
}

impl std::fmt::Display for IntelligenceError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Forbidden => f.write_str("forbidden"),
            Self::NotFound => f.write_str("not_found"),
            Self::InvalidInput(code) => f.write_str(code),
        }
    }
}

impl std::error::Error for IntelligenceError {}

// ── E2: Error Clustering ────────────────────────────────────────────────────

#[derive(Debug, Clone)]
pub struct FailingStudentSnapshot {
    pub submission_id: String,
    pub language: String,
    pub verdict: String,
    pub score_basis_points: u16,
    pub source: String,
    pub first_failing_case: Option<usize>,
    pub first_failing_group: Option<usize>,
    pub compiler_signature: Option<String>,
}

#[derive(Debug, Clone)]
pub struct ErrorClusterSnapshotSet {
    pub scope_kind: String,
    pub scope_label: String,
    pub problem_id: String,
    pub revision: String,
    pub problem_title: String,
    pub problem_difficulty: String,
    pub problem_tags: Vec<String>,
    pub problem_statement: String,
    pub time_limit_ms: i32,
    pub memory_limit_mib: i32,
    pub enrolled_count: usize,
    pub submitted_count: usize,
    pub accepted_count: usize,
    pub avg_score_bp: u16,
    pub total_failing_submissions: usize,
    pub references: Vec<SavedReference>,
    pub failing_students: Vec<FailingStudentSnapshot>,
}

#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct ErrorCluster {
    pub cluster_id: String,
    pub verdict: String,
    pub language: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub first_failing_case: Option<usize>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub first_failing_group: Option<usize>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub compiler_signature: Option<String>,
    pub student_count: usize,
    pub student_ratio_bp: u16,
    pub ast_similarity_avg: f64,
    pub label: String,
    pub diagnosis_hint: String,
    pub anonymized_excerpt: String,
    pub sample_submission_ids: Vec<String>,
}

#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct ErrorClusterSummary {
    pub enrolled_count: usize,
    pub submitted_count: usize,
    pub accepted_count: usize,
    pub failing_student_count: usize,
    pub total_failing_submissions: usize,
    pub pass_rate_bp: u16,
    pub avg_score_bp: u16,
}

#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct ErrorClusterReport {
    pub scope_kind: String,
    pub scope_label: String,
    pub problem_id: String,
    pub revision: String,
    pub problem_title: String,
    pub summary: ErrorClusterSummary,
    pub clusters: Vec<ErrorCluster>,
}

// ── E1: Review Kit ──────────────────────────────────────────────────────────

#[derive(Debug, Clone, Serialize)]
pub struct ReviewKitResponse {
    pub scope_kind: String,
    pub scope_label: String,
    pub problem_id: String,
    pub problem_title: String,
    pub generated_at: i64,
    pub ai_enhanced: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub ai_model: Option<String>,
    pub summary: ErrorClusterSummary,
    pub clusters: Vec<ErrorCluster>,
    pub follow_up_variants: Vec<ProblemVariantItem>,
    pub markdown: String,
}

// ── E4: Same-Topic Variant Training ─────────────────────────────────────────

#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
pub struct ProblemVariantItem {
    pub problem_id: String,
    pub title: String,
    pub difficulty: String,
    pub tags: Vec<String>,
    pub shared_tags: Vec<String>,
    pub difficulty_delta: i8,
    pub solved: bool,
    pub reason: String,
}

#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
pub struct ProblemVariantsResponse {
    pub source_problem_id: String,
    pub source_title: String,
    pub source_difficulty: String,
    pub source_tags: Vec<String>,
    pub variants: Vec<ProblemVariantItem>,
}

#[derive(Debug, Clone)]
pub struct SourceProblemContext {
    pub problem_id: String,
    pub revision: String,
    pub title: String,
    pub statement: String,
    pub difficulty: Difficulty,
    pub tags: Vec<String>,
}

// ── Deterministic Helpers ───────────────────────────────────────────────────

fn difficulty_rank(diff: &str) -> i8 {
    match diff {
        "introductory" => 0,
        "basic" => 1,
        "intermediate" => 2,
        "advanced" => 3,
        "challenge" => 4,
        "elite" => 5,
        "extreme" => 6,
        _ => 1,
    }
}

fn parse_difficulty(diff: &str) -> Difficulty {
    match diff {
        "introductory" => Difficulty::Introductory,
        "basic" => Difficulty::Basic,
        "intermediate" => Difficulty::Intermediate,
        "advanced" => Difficulty::Advanced,
        "challenge" => Difficulty::Challenge,
        "elite" => Difficulty::Elite,
        "extreme" => Difficulty::Extreme,
        _ => Difficulty::Unrated,
    }
}

/// Normalize compiler diagnostics into a deterministic, anonymized signature by stripping
/// file names, line/column numbers, and quoted user identifier names.
pub fn normalize_compiler_signature(raw: &str) -> String {
    let first_relevant = raw
        .lines()
        .map(str::trim)
        .find(|line| {
            !line.is_empty()
                && (line.contains("error:")
                    || line.contains("Error:")
                    || line.contains("SyntaxError")
                    || line.contains("IndentationError")
                    || line.contains("NameError")
                    || line.contains("TypeError"))
        })
        .or_else(|| raw.lines().map(str::trim).find(|l| !l.is_empty()))
        .unwrap_or("compilation_error");

    // Strip leading file:line:col: prefixes (e.g. submission.cpp:12:5: or submission.py:4:1:)
    let mut cleaned = first_relevant;
    for prefix in [
        "submission.py:",
        "submission.cpp:",
        "Main.java:",
        "submission.rs:",
        "main.go:",
        "/tmp/",
    ] {
        if let Some(pos) = cleaned.find(prefix) {
            let tail = &cleaned[pos + prefix.len()..];
            // Skip digits and colons after the filename
            let rest =
                tail.trim_start_matches(|c: char| c.is_ascii_digit() || c == ':' || c == ' ');
            if !rest.is_empty() {
                cleaned = rest;
                break;
            }
        }
    }

    // Redact preprocessor/static_assert payloads that can carry arbitrary user-authored text.
    let lower_cleaned = cleaned.to_ascii_lowercase();
    if lower_cleaned.contains("#error") || lower_cleaned.contains("#warning") {
        return "preprocessor_error".to_owned();
    }
    if lower_cleaned.contains("static_assert") {
        return "static_assert_failed".to_owned();
    }

    // Replace quoted identifiers ('foo', `bar`, "baz") with `<id>` and numbers with `<n>`.
    let mut out = String::with_capacity(cleaned.len().min(120));
    let chars: Vec<char> = cleaned.chars().collect();
    let mut i = 0;
    while i < chars.len() && out.len() < 110 {
        let ch = chars[i];
        if ch == '\'' || ch == '`' || ch == '"' {
            let quote = ch;
            i += 1;
            while i < chars.len() && chars[i] != quote {
                i += 1;
            }
            if i < chars.len() {
                i += 1;
            }
            out.push_str("<id>");
            continue;
        }
        if ch.is_ascii_digit() {
            while i < chars.len() && chars[i].is_ascii_digit() {
                i += 1;
            }
            out.push_str("<n>");
            continue;
        }
        out.push(ch);
        i += 1;
    }
    let normalized = out.split_whitespace().collect::<Vec<_>>().join(" ");
    if normalized.is_empty() {
        "compilation_error".to_owned()
    } else {
        normalized
    }
}

fn sanitize_snippet(source: &str) -> String {
    let mut lines: Vec<String> = Vec::new();
    let mut total_chars = 0usize;
    for line in source.lines() {
        let trimmed = line.trim();
        let lower = trimmed.to_ascii_lowercase();
        let is_comment_like = trimmed.starts_with("//")
            || trimmed.starts_with('#')
            || trimmed.starts_with("/*")
            || trimmed.starts_with('*')
            || trimmed.starts_with("\"\"\"")
            || trimmed.starts_with("'''");
        let has_pii_marker = lower.contains("author")
            || lower.contains("email")
            || lower.contains("student_id")
            || trimmed.contains("姓名")
            || trimmed.contains("学号")
            || (is_comment_like && trimmed.contains('@'));
        if has_pii_marker {
            continue;
        }
        if total_chars + line.chars().count() > MAX_EXCERPT_CHARS {
            let remain = MAX_EXCERPT_CHARS.saturating_sub(total_chars);
            if remain > 16 {
                let partial: String = line.chars().take(remain).collect();
                lines.push(format!("{partial}…"));
            }
            lines.push("... (truncated)".to_owned());
            break;
        }
        total_chars += line.chars().count() + 1;
        lines.push(line.to_owned());
    }
    lines.join("\n")
}

fn safe_markdown_fence(content: &str) -> &'static str {
    if content.contains("```") {
        "~~~~"
    } else {
        "```"
    }
}

fn structural_similarity(lang: &str, left_src: &str, right_src: &str) -> f64 {
    let ast_lang = match lang {
        "python3" => Some(SimLanguage::Python),
        "cpp" => Some(SimLanguage::Cpp),
        _ => None,
    };
    if let Some(language) = ast_lang {
        let l = [ReferenceSolution {
            language,
            source: left_src,
        }];
        let r = [ReferenceSolution {
            language,
            source: right_src,
        }];
        if let Some(ev) = compare_problems(&l, &r).best_match {
            return ev.ordered_coverage;
        }
        // Fall back to token shingles for very short scripts (<4 AST fragments).
        return compare_token_shingles(left_src, right_src)
            .map(|(_, cov, _)| cov)
            .unwrap_or_else(|| {
                if left_src.trim() == right_src.trim() {
                    1.0
                } else {
                    0.0
                }
            });
    }
    compare_token_shingles(left_src, right_src)
        .map(|(_, cov, _)| cov)
        .unwrap_or_else(|| {
            if left_src.trim() == right_src.trim() {
                1.0
            } else {
                0.0
            }
        })
}

fn verdict_label_zh(verdict: &str) -> &'static str {
    match verdict {
        "wrong_answer" => "答案错误 (WA)",
        "time_limit_exceeded" => "运行超时 (TLE)",
        "memory_limit_exceeded" => "内存超限 (MLE)",
        "runtime_error" => "运行错误 (RE)",
        "compilation_error" => "编译错误 (CE)",
        "output_limit_exceeded" => "输出超限 (OLE)",
        _ => "未通过",
    }
}

fn build_cluster_diagnosis(
    verdict: &str,
    first_case: Option<usize>,
    first_group: Option<usize>,
    ce_sig: Option<&str>,
    time_limit_ms: i32,
    memory_limit_mib: i32,
) -> String {
    match verdict {
        "compilation_error" => format!(
            "高频语法/编译问题（{}）：建议重点回顾基本语法规范、头文件/导入声明与括号分号配对。",
            ce_sig.unwrap_or("编译失败")
        ),
        "time_limit_exceeded" => format!(
            "程序在 {}ms 时限内超时{}：重点剖析算法时间复杂度，引导学生将暴力嵌套循环优化至更优复杂度，并检查输入输出缓冲。",
            time_limit_ms,
            first_case
                .map(|c| format!("（集中卡在测试点 #{c}）"))
                .unwrap_or_default()
        ),
        "memory_limit_exceeded" => format!(
            "内存超出 {} MiB 上限：排查过大静态数组、未释放的递归状态或可滚动压缩的 DP 维度。",
            memory_limit_mib
        ),
        "runtime_error" => format!(
            "运行时异常{}：重点检查数组下标越界、除零、空输入/边界值解析及递归栈深度。",
            first_case
                .map(|c| format!("（首现于测试点 #{c}）"))
                .unwrap_or_default()
        ),
        "wrong_answer" => {
            if first_case == Some(1) {
                "首测点即出现答案错误：优先核对输入/输出格式、样例理解与核心公式推导。".to_owned()
            } else if let Some(c) = first_case {
                format!(
                    "前序基础用例通过但卡在{}测试点 #{c}：典型边界条件遗漏（如极值、零值、溢出、排序稳定性或特殊分支）。",
                    first_group
                        .map(|g| format!("子任务 #{g} "))
                        .unwrap_or_default()
                )
            } else {
                "逻辑结果与期望不一致：建议对照边界样例逐步追踪变量状态变化。".to_owned()
            }
        }
        _ => "建议结合代表性反例逐步调试输入解析与核心状态转移。".to_owned(),
    }
}

fn rate_bp(count: usize, total: usize, empty: u16) -> u16 {
    (count as u128 * 10_000)
        .checked_div(total as u128)
        .map_or(empty, |rate| rate.min(10_000) as u16)
}

/// Pure-CPU deterministic error clustering (run inside `spawn_blocking`).
pub fn compute_error_clusters(set: &ErrorClusterSnapshotSet) -> ErrorClusterReport {
    let failing_student_count = set.failing_students.len();
    let pass_rate_bp = rate_bp(set.accepted_count, set.submitted_count, 0);
    let summary = ErrorClusterSummary {
        enrolled_count: set.enrolled_count,
        submitted_count: set.submitted_count,
        accepted_count: set.accepted_count,
        failing_student_count,
        total_failing_submissions: set.total_failing_submissions,
        pass_rate_bp,
        avg_score_bp: set.avg_score_bp,
    };

    // Step 1: Partition failing students into deterministic coarse buckets:
    // (verdict, first_failing_group, first_failing_case, compiler_signature, language)
    type BucketKey = (String, Option<usize>, Option<usize>, Option<String>, String);
    let mut buckets: BTreeMap<BucketKey, Vec<&FailingStudentSnapshot>> = BTreeMap::new();
    for snap in &set.failing_students {
        let key = (
            snap.verdict.clone(),
            snap.first_failing_group,
            snap.first_failing_case,
            snap.compiler_signature.clone(),
            snap.language.clone(),
        );
        buckets.entry(key).or_default().push(snap);
    }

    // Step 2: Within each bucket, refine non-CE buckets via greedy AST / structural similarity
    // clustering so distinct wrong algorithms failing on the same case separate cleanly!
    struct RawCluster<'a> {
        verdict: String,
        language: String,
        first_case: Option<usize>,
        first_group: Option<usize>,
        ce_sig: Option<String>,
        members: Vec<&'a FailingStudentSnapshot>,
        sim_sum: f64,
        sim_pairs: usize,
    }

    let mut raw_clusters: Vec<RawCluster<'_>> = Vec::new();
    for ((verdict, first_group, first_case, ce_sig, language), members) in buckets {
        if verdict == "compilation_error" || members.len() == 1 {
            raw_clusters.push(RawCluster {
                verdict,
                language,
                first_case,
                first_group,
                ce_sig,
                members,
                sim_sum: 1.0,
                sim_pairs: 1,
            });
            continue;
        }
        let mut sub_clusters: Vec<RawCluster<'_>> = Vec::new();
        for snap in members {
            let mut best_idx = None;
            let mut best_sim = 0.0_f64;
            for (idx, cl) in sub_clusters.iter().enumerate() {
                let leader = cl.members[0];
                let sim = structural_similarity(&language, &leader.source, &snap.source);
                if sim >= AST_CLUSTER_THRESHOLD && sim > best_sim {
                    best_sim = sim;
                    best_idx = Some(idx);
                }
            }
            if let Some(idx) = best_idx {
                let cl = &mut sub_clusters[idx];
                cl.members.push(snap);
                cl.sim_sum += best_sim;
                cl.sim_pairs += 1;
            } else {
                sub_clusters.push(RawCluster {
                    verdict: verdict.clone(),
                    language: language.clone(),
                    first_case,
                    first_group,
                    ce_sig: ce_sig.clone(),
                    members: vec![snap],
                    sim_sum: 1.0,
                    sim_pairs: 1,
                });
            }
        }
        raw_clusters.extend(sub_clusters);
    }

    // Sort by affected student count descending, then verdict & case index.
    raw_clusters.sort_by(|a, b| {
        b.members
            .len()
            .cmp(&a.members.len())
            .then_with(|| a.verdict.cmp(&b.verdict))
            .then_with(|| a.first_case.cmp(&b.first_case))
            .then_with(|| a.language.cmp(&b.language))
    });

    let denom = set.submitted_count.max(failing_student_count).max(1);
    let mut clusters = Vec::with_capacity(raw_clusters.len().min(20));
    for (idx, cl) in raw_clusters.into_iter().take(20).enumerate() {
        let count = cl.members.len();
        let ratio_bp = u16::try_from(((count * 10_000) / denom).min(10_000)).unwrap_or(0);
        let ast_sim = if cl.sim_pairs > 0 {
            ((cl.sim_sum / cl.sim_pairs as f64) * 1000.0).round() / 1000.0
        } else {
            1.0
        };
        let label = if let Some(sig) = &cl.ce_sig {
            format!("编译错误：{sig}")
        } else if let Some(case_no) = cl.first_case {
            let grp = cl
                .first_group
                .map(|g| format!("子任务 #{g} · "))
                .unwrap_or_default();
            let struct_tag = if count > 1 {
                "（同类结构模式）"
            } else {
                ""
            };
            format!(
                "{grp}测试点 #{case_no} {}{struct_tag}",
                verdict_label_zh(&cl.verdict)
            )
        } else {
            format!("{}（{}）", verdict_label_zh(&cl.verdict), cl.language)
        };
        let diagnosis_hint = build_cluster_diagnosis(
            &cl.verdict,
            cl.first_case,
            cl.first_group,
            cl.ce_sig.as_deref(),
            set.time_limit_ms,
            set.memory_limit_mib,
        );
        let excerpt = sanitize_snippet(&cl.members[0].source);
        let sample_submission_ids = cl
            .members
            .iter()
            .take(5)
            .map(|m| m.submission_id.clone())
            .collect();
        clusters.push(ErrorCluster {
            cluster_id: format!("E{}", idx + 1),
            verdict: cl.verdict,
            language: cl.language,
            first_failing_case: cl.first_case,
            first_failing_group: cl.first_group,
            compiler_signature: cl.ce_sig,
            student_count: count,
            student_ratio_bp: ratio_bp,
            ast_similarity_avg: ast_sim,
            label,
            diagnosis_hint,
            anonymized_excerpt: excerpt,
            sample_submission_ids,
        });
    }

    ErrorClusterReport {
        scope_kind: set.scope_kind.clone(),
        scope_label: set.scope_label.clone(),
        problem_id: set.problem_id.clone(),
        revision: set.revision.clone(),
        problem_title: set.problem_title.clone(),
        summary,
        clusters,
    }
}

/// Pure deterministic Markdown lesson review-kit generator (E1).
pub fn render_deterministic_review_kit_markdown(
    set: &ErrorClusterSnapshotSet,
    report: &ErrorClusterReport,
    variants: &[ProblemVariantItem],
    ai_polish: Option<&crate::ai::ReviewKitPolish>,
) -> String {
    let mut md = String::with_capacity(4096);
    md.push_str(&format!(
        "# 讲评教案：{}（`{}`）\n\n",
        report.problem_title, report.problem_id
    ));
    md.push_str(&format!(
        "- **范围**：{} · 版本 `{}`\n",
        report.scope_label, report.revision
    ));
    md.push_str(&format!(
        "- **知识点标签**：{}\n",
        if set.problem_tags.is_empty() {
            "未标注".to_owned()
        } else {
            set.problem_tags.join(" / ")
        }
    ));
    md.push_str(&format!(
        "- **限制**：时间 `{} ms` · 内存 `{} MiB`\n\n",
        set.time_limit_ms, set.memory_limit_mib
    ));

    let s = &report.summary;
    md.push_str("## 1. 整体作答概况\n\n");
    md.push_str("| 应交人数 | 已提交 | 通过人数 (AC) | 通过率 | 平均分 | 待订正/未通过 |\n");
    md.push_str("| :---: | :---: | :---: | :---: | :---: | :---: |\n");
    md.push_str(&format!(
        "| {} | {} | {} | {:.1}% | {:.1} | {} |\n\n",
        s.enrolled_count,
        s.submitted_count,
        s.accepted_count,
        f64::from(s.pass_rate_bp) / 100.0,
        f64::from(s.avg_score_bp) / 100.0,
        s.failing_student_count
    ));

    md.push_str("## 2. 高频错误聚类与典型反例剖析\n\n");
    if report.clusters.is_empty() {
        md.push_str("> 本次提交暂无未通过错误聚类，全员表现良好，可直接进入拓展变式训练。\n\n");
    } else {
        for cl in report.clusters.iter().take(5) {
            md.push_str(&format!(
                "### {} · {}（共 {} 人，占提交 {:.1}%）\n\n",
                cl.cluster_id,
                cl.label,
                cl.student_count,
                f64::from(cl.student_ratio_bp) / 100.0
            ));
            md.push_str(&format!("- **诊断建议**：{}\n", cl.diagnosis_hint));
            if cl.student_count > 1 {
                md.push_str(&format!(
                    "- **代码结构相似度均值**：`{:.0}%`（{}）\n",
                    cl.ast_similarity_avg * 100.0,
                    cl.language
                ));
            }
            if !cl.anonymized_excerpt.trim().is_empty() {
                let fence_lang = match cl.language.as_str() {
                    "python3" => "python",
                    other => other,
                };
                let fence = safe_markdown_fence(&cl.anonymized_excerpt);
                md.push_str("\n**脱敏典型片段：**\n\n");
                md.push_str(&format!(
                    "{fence}{fence_lang}\n{}\n{fence}\n\n",
                    cl.anonymized_excerpt
                ));
            }
        }
    }

    md.push_str("## 3. 正解思路与参考实现\n\n");
    if let Some(ref_sol) = set.references.first() {
        let lang = match ref_sol.language {
            SimLanguage::Python => "python",
            SimLanguage::Cpp => "cpp",
        };
        let trimmed = ref_sol.source.trim();
        let fence = safe_markdown_fence(trimmed);
        md.push_str(&format!("{fence}{lang}\n{trimmed}\n{fence}\n\n"));
    } else {
        md.push_str("> 当前题目版本尚未绑定官方参考解，可在「教师出题 → 参考解管理」中补充，补充后教案将自动内嵌标程。\n\n");
    }

    if let Some(polish) = ai_polish {
        md.push_str("## 4. 教学讲解要点（智能教研辅助）\n\n");
        md.push_str(&format!("{}\n\n", polish.teaching_notes.trim()));
        if !polish.pitfall_walkthrough.is_empty() {
            md.push_str("### 易错点逐项拆解\n\n");
            for item in &polish.pitfall_walkthrough {
                md.push_str(&format!("- {item}\n"));
            }
            md.push('\n');
        }
        if !polish.live_demo_plan.is_empty() {
            md.push_str("### 课堂演示节奏\n\n");
            for (idx, step) in polish.live_demo_plan.iter().enumerate() {
                md.push_str(&format!("{}. {step}\n", idx + 1));
            }
            md.push('\n');
        }
    } else {
        md.push_str("## 4. 课堂讲评提纲（建议 15–20 分钟）\n\n");
        md.push_str("1. **题意与边界复盘（3 分钟）**：带领学生重读输入输出约束与数据范围，明确时间与空间预算。\n");
        if let Some(top) = report.clusters.first() {
            md.push_str(&format!(
                "2. **高频错因现场反例（7 分钟）**：重点演示「{}」（涉及 {} 名同学），用最小反例对比期望输出与实际输出。\n",
                top.label, top.student_count
            ));
        } else {
            md.push_str(
                "2. **多解对比与优化（7 分钟）**：对比不同语言与算法实现的清晰度与常数开销。\n",
            );
        }
        md.push_str("3. **标程拆解与现场订正（5 分钟）**：梳理核心不变量，指导未通过学生在作业页完成订正并重新提交。\n\n");
    }

    if !variants.is_empty() {
        md.push_str("## 5. 课后同知识点巩固变式推荐\n\n");
        for v in variants.iter().take(4) {
            md.push_str(&format!(
                "- **`{}` {}**（难度 `{}`）— {}\n",
                v.problem_id, v.title, v.difficulty, v.reason
            ));
        }
        md.push('\n');
    }

    md
}

fn first_failing_case_from_details(val: Option<Value>) -> (Option<usize>, Option<usize>) {
    let Some(v) = val else {
        return (None, None);
    };
    let Ok(details) = serde_json::from_value::<JudgeAttemptDetails>(v) else {
        return (None, None);
    };
    for c in &details.cases {
        if c.state == CaseState::Judged && c.verdict != Some(crate::runtime::RunResult::Accepted) {
            return (Some(c.case_index + 1), Some(c.group_index + 1));
        }
    }
    (None, None)
}

impl Store {
    // ── E2: Load Assignment & Contest Failing Snapshots ─────────────────────

    pub fn load_assignment_error_snapshot(
        &mut self,
        teacher: &Principal,
        class_id: &str,
        assignment_id: &str,
    ) -> Result<ErrorClusterSnapshotSet> {
        if teacher.role() != Role::Teacher {
            return Err(IntelligenceError::Forbidden.into());
        }
        if class_id.is_empty()
            || assignment_id.is_empty()
            || class_id.contains('\0')
            || assignment_id.contains('\0')
        {
            return Err(IntelligenceError::NotFound.into());
        }
        let Some(arow) = self.client.query_opt(
            "SELECT a.problem_id, a.revision, a.students, a.target_tiers,
                    COALESCE(st.title, a.problem_id) AS title,
                    COALESCE(st.difficulty, 'unrated') AS difficulty,
                    COALESCE(st.tags, ARRAY[]::text[]) AS tags,
                    COALESCE(st.statement, '') AS statement,
                    v.time_limit_ms, v.memory_limit_mib,
                    (SELECT r.reference_solutions FROM public.codenexus_v2_problem_references r
                     WHERE r.problem_id = a.problem_id AND r.revision = a.revision) AS refs
             FROM public.codenexus_v2_core_proj_assignments a
             JOIN public.codenexus_v2_problem_versions v
               ON v.problem_id = a.problem_id AND v.revision = a.revision
             LEFT JOIN public.codenexus_v2_scoped_statements st
               ON st.problem_id = a.problem_id AND st.revision = a.revision
             WHERE a.class_id = $1 AND a.assignment_id = $2 AND $3 = ANY(a.teachers)",
            &[&class_id, &assignment_id, &teacher.id()],
        )?
        else {
            return Err(IntelligenceError::NotFound.into());
        };
        let problem_id: String = arow.get(0);
        let revision: String = arow.get(1);
        let all_students: Vec<String> = arow.get(2);
        let target_tiers: Option<Vec<String>> = arow.get(3);
        let enrolled_students = if let Some(ref tiers) = target_tiers {
            if tiers.is_empty() {
                all_students
            } else {
                let rows = self.client.query(
                    "SELECT learner_id, tier FROM public.codenexus_v2_core_proj_class_tiers WHERE class_id = $1",
                    &[&class_id],
                )?;
                let mut tier_map: BTreeMap<String, String> = BTreeMap::new();
                for row in rows {
                    tier_map.insert(row.get(0), row.get(1));
                }
                all_students
                    .into_iter()
                    .filter(|sid| {
                        let tier = tier_map.get(sid).map(String::as_str).unwrap_or("standard");
                        tiers.iter().any(|t| t == tier)
                    })
                    .collect()
            }
        } else {
            all_students
        };
        let refs_val: Option<Value> = arow.get(10);
        let references: Vec<SavedReference> = match refs_val {
            Some(v) => serde_json::from_value(v).unwrap_or_default(),
            None => Vec::new(),
        };

        let sub_rows = self.client.query(
            "WITH ranked AS (
                 SELECT s.id, s.learner_id, s.language, s.source,
                        t.attempt, t.result, t.score_basis_points::integer AS score_bp,
                        row_number() OVER (
                            PARTITION BY s.learner_id
                            ORDER BY s.received_at DESC, s.id COLLATE \"C\" DESC
                        ) AS rn
                 FROM public.codenexus_v2_submissions s
                 JOIN public.codenexus_v2_all_tasks t ON t.submission_id = s.id
                 WHERE s.class_id = $1 AND s.assignment_id = $2
                   AND s.learner_id = ANY($3)
                   AND t.result IS NOT NULL AND t.result <> '\"system_error\"'::jsonb
             )
             SELECT r.id, r.learner_id, r.language, r.source, r.result, r.score_bp,
                    d.details, cd.message
             FROM ranked r
             LEFT JOIN public.codenexus_v2_judge_details d
               ON d.submission_id = r.id AND d.attempt = r.attempt
             LEFT JOIN public.codenexus_v2_compile_diagnostics cd
               ON cd.submission_id = r.id AND cd.attempt = r.attempt
             WHERE r.rn = 1
             ORDER BY r.learner_id COLLATE \"C\" ASC",
            &[&class_id, &assignment_id, &enrolled_students],
        )?;

        let total_failing_submissions: i64 = self
            .client
            .query_one(
                "SELECT count(*)::bigint
                 FROM public.codenexus_v2_submissions s
                 JOIN public.codenexus_v2_all_tasks t ON t.submission_id = s.id
                 WHERE s.class_id = $1 AND s.assignment_id = $2
                   AND s.learner_id = ANY($3)
                   AND t.result IS NOT NULL
                   AND t.result <> '\"accepted\"'::jsonb
                   AND t.result <> '\"system_error\"'::jsonb",
                &[&class_id, &assignment_id, &enrolled_students],
            )?
            .get(0);

        let mut accepted_count = 0usize;
        let mut score_sum = 0i64;
        let mut failing_students = Vec::new();
        for row in &sub_rows {
            let res_val: Value = row.get(4);
            let verdict = res_val.as_str().unwrap_or("wrong_answer").to_owned();
            let score_bp =
                u16::try_from(row.get::<_, Option<i32>>(5).unwrap_or(0).clamp(0, 10_000))
                    .unwrap_or(0);
            score_sum += i64::from(score_bp);
            if verdict == "accepted" {
                accepted_count += 1;
                continue;
            }
            if failing_students.len() >= MAX_CLUSTER_STUDENTS {
                continue;
            }
            let (first_case, first_group) = first_failing_case_from_details(row.get(6));
            let compiler_signature = if verdict == "compilation_error" {
                let diag_bytes: Option<Vec<u8>> = row.get(7);
                let raw = diag_bytes
                    .map(|b| String::from_utf8_lossy(&b).into_owned())
                    .unwrap_or_default();
                Some(normalize_compiler_signature(&raw))
            } else {
                None
            };
            let source_bytes: Vec<u8> = row.get(3);
            failing_students.push(FailingStudentSnapshot {
                submission_id: row.get(0),
                language: row.get(2),
                verdict,
                score_basis_points: score_bp,
                source: String::from_utf8_lossy(&source_bytes).into_owned(),
                first_failing_case: first_case,
                first_failing_group: first_group,
                compiler_signature,
            });
        }
        let submitted_count = sub_rows.len();
        let avg_score_bp = if submitted_count > 0 {
            u16::try_from((score_sum / submitted_count as i64).clamp(0, 10_000)).unwrap_or(0)
        } else {
            0
        };

        Ok(ErrorClusterSnapshotSet {
            scope_kind: "assignment".to_owned(),
            scope_label: format!("班级作业 {class_id} / {assignment_id}"),
            problem_id,
            revision,
            problem_title: arow.get(4),
            problem_difficulty: arow.get(5),
            problem_tags: arow.get(6),
            problem_statement: arow.get(7),
            time_limit_ms: arow.get(8),
            memory_limit_mib: arow.get(9),
            enrolled_count: enrolled_students.len(),
            submitted_count,
            accepted_count,
            avg_score_bp,
            total_failing_submissions: usize::try_from(total_failing_submissions).unwrap_or(0),
            references,
            failing_students,
        })
    }

    pub fn load_contest_error_snapshot(
        &mut self,
        organizer: &Principal,
        contest_id: &str,
        problem_id: &str,
    ) -> Result<ErrorClusterSnapshotSet> {
        if organizer.role() != Role::Teacher {
            return Err(IntelligenceError::Forbidden.into());
        }
        if contest_id.is_empty()
            || problem_id.is_empty()
            || contest_id.contains('\0')
            || problem_id.contains('\0')
        {
            return Err(IntelligenceError::NotFound.into());
        }
        let Some(crow) = self.client.query_opt(
            "SELECT cp.revision,
                    COALESCE(st.title, cp.problem_id) AS title,
                    COALESCE(st.difficulty, 'unrated') AS difficulty,
                    COALESCE(st.tags, ARRAY[]::text[]) AS tags,
                    COALESCE(st.statement, '') AS statement,
                    v.time_limit_ms, v.memory_limit_mib,
                    (SELECT r.reference_solutions FROM public.codenexus_v2_problem_references r
                     WHERE r.problem_id = cp.problem_id AND r.revision = cp.revision) AS refs,
                    (SELECT count(*)::bigint FROM public.codenexus_v2_active_contest_registrations r
                     WHERE r.contest_id = c.contest_id) AS reg_count
             FROM public.codenexus_v2_contests c
             JOIN public.codenexus_v2_contest_problems cp ON cp.contest_id = c.contest_id
             JOIN public.codenexus_v2_problem_versions v
               ON v.problem_id = cp.problem_id AND v.revision = cp.revision
             LEFT JOIN public.codenexus_v2_scoped_statements st
               ON st.problem_id = cp.problem_id AND st.revision = cp.revision
             WHERE c.contest_id = $1 AND cp.problem_id = $2 AND c.organizer_id = $3",
            &[&contest_id, &problem_id, &organizer.id()],
        )?
        else {
            return Err(IntelligenceError::NotFound.into());
        };
        let revision: String = crow.get(0);
        let refs_val: Option<Value> = crow.get(7);
        let references: Vec<SavedReference> = match refs_val {
            Some(v) => serde_json::from_value(v).unwrap_or_default(),
            None => Vec::new(),
        };
        let enrolled_count = usize::try_from(crow.get::<_, i64>(8)).unwrap_or(0);

        let sub_rows = self.client.query(
            "WITH ranked AS (
                 SELECT s.id, s.learner_id, s.language, s.source,
                        t.attempt, t.result, t.score_basis_points::integer AS score_bp,
                        row_number() OVER (
                            PARTITION BY s.learner_id
                            ORDER BY s.contest_received_at_us DESC, s.id COLLATE \"C\" DESC
                        ) AS rn
                 FROM public.codenexus_v2_submissions s
                 JOIN public.codenexus_v2_all_tasks t ON t.submission_id = s.id
                 WHERE s.contest_id = $1 AND s.problem_id = $2 AND s.contest_official
                   AND t.result IS NOT NULL AND t.result <> '\"system_error\"'::jsonb
             )
             SELECT r.id, r.learner_id, r.language, r.source, r.result, r.score_bp,
                    d.details, cd.message
             FROM ranked r
             LEFT JOIN public.codenexus_v2_judge_details d
               ON d.submission_id = r.id AND d.attempt = r.attempt
             LEFT JOIN public.codenexus_v2_compile_diagnostics cd
               ON cd.submission_id = r.id AND cd.attempt = r.attempt
             WHERE r.rn = 1
             ORDER BY r.learner_id COLLATE \"C\" ASC",
            &[&contest_id, &problem_id],
        )?;

        let total_failing_submissions: i64 = self
            .client
            .query_one(
                "SELECT count(*)::bigint
                 FROM public.codenexus_v2_submissions s
                 JOIN public.codenexus_v2_all_tasks t ON t.submission_id = s.id
                 WHERE s.contest_id = $1 AND s.problem_id = $2 AND s.contest_official
                   AND t.result IS NOT NULL
                   AND t.result <> '\"accepted\"'::jsonb
                   AND t.result <> '\"system_error\"'::jsonb",
                &[&contest_id, &problem_id],
            )?
            .get(0);

        let mut accepted_count = 0usize;
        let mut score_sum = 0i64;
        let mut failing_students = Vec::new();
        for row in &sub_rows {
            let res_val: Value = row.get(4);
            let verdict = res_val.as_str().unwrap_or("wrong_answer").to_owned();
            let score_bp =
                u16::try_from(row.get::<_, Option<i32>>(5).unwrap_or(0).clamp(0, 10_000))
                    .unwrap_or(0);
            score_sum += i64::from(score_bp);
            if verdict == "accepted" {
                accepted_count += 1;
                continue;
            }
            if failing_students.len() >= MAX_CLUSTER_STUDENTS {
                continue;
            }
            let (first_case, first_group) = first_failing_case_from_details(row.get(6));
            let compiler_signature = if verdict == "compilation_error" {
                let diag_bytes: Option<Vec<u8>> = row.get(7);
                let raw = diag_bytes
                    .map(|b| String::from_utf8_lossy(&b).into_owned())
                    .unwrap_or_default();
                Some(normalize_compiler_signature(&raw))
            } else {
                None
            };
            let source_bytes: Vec<u8> = row.get(3);
            failing_students.push(FailingStudentSnapshot {
                submission_id: row.get(0),
                language: row.get(2),
                verdict,
                score_basis_points: score_bp,
                source: String::from_utf8_lossy(&source_bytes).into_owned(),
                first_failing_case: first_case,
                first_failing_group: first_group,
                compiler_signature,
            });
        }
        let submitted_count = sub_rows.len();
        let avg_score_bp = if submitted_count > 0 {
            u16::try_from((score_sum / submitted_count as i64).clamp(0, 10_000)).unwrap_or(0)
        } else {
            0
        };

        Ok(ErrorClusterSnapshotSet {
            scope_kind: "contest".to_owned(),
            scope_label: format!("竞赛 {contest_id}"),
            problem_id: problem_id.to_owned(),
            revision,
            problem_title: crow.get(1),
            problem_difficulty: crow.get(2),
            problem_tags: crow.get(3),
            problem_statement: crow.get(4),
            time_limit_ms: crow.get(5),
            memory_limit_mib: crow.get(6),
            enrolled_count,
            submitted_count,
            accepted_count,
            avg_score_bp,
            total_failing_submissions: usize::try_from(total_failing_submissions).unwrap_or(0),
            references,
            failing_students,
        })
    }

    // ── E4: Same-Topic Variant Matching ─────────────────────────────────────

    pub fn load_source_problem_context(
        &mut self,
        viewer: &Principal,
        problem_id: &str,
    ) -> Result<SourceProblemContext> {
        if problem_id.is_empty() || problem_id.contains('\0') {
            return Err(IntelligenceError::NotFound.into());
        }
        if let Some(row) = self.client.query_opt(
            "SELECT problem_id, revision, title, statement, difficulty, tags
             FROM public.codenexus_v2_visible_catalog
             WHERE problem_id = $1",
            &[&problem_id],
        )? {
            return Ok(SourceProblemContext {
                problem_id: row.get(0),
                revision: row.get(1),
                title: row.get(2),
                statement: row.get(3),
                difficulty: parse_difficulty(&row.get::<_, String>(4)),
                tags: row.get(5),
            });
        }
        if viewer.role() == Role::Teacher {
            if let Some(row) = self.client.query_opt(
                "SELECT s.problem_id, s.revision, s.title, s.statement, s.difficulty, s.tags
                 FROM public.codenexus_v2_problem_statements s
                 JOIN public.codenexus_v2_problem_authors a ON a.problem_id = s.problem_id
                 WHERE s.problem_id = $1 AND a.teacher_id = $2
                 ORDER BY s.publication_order DESC LIMIT 1",
                &[&problem_id, &viewer.id()],
            )? {
                return Ok(SourceProblemContext {
                    problem_id: row.get(0),
                    revision: row.get(1),
                    title: row.get(2),
                    statement: row.get(3),
                    difficulty: parse_difficulty(&row.get::<_, String>(4)),
                    tags: row.get(5),
                });
            }
            if let Some(row) = self.client.query_opt(
                "SELECT d.problem_id, d.revision, d.title, d.statement, d.difficulty, d.tags
                 FROM public.codenexus_v2_problem_drafts d
                 JOIN public.codenexus_v2_problem_authors a ON a.problem_id = d.problem_id
                 WHERE d.problem_id = $1 AND a.teacher_id = $2
                 ORDER BY d.revision DESC LIMIT 1",
                &[&problem_id, &viewer.id()],
            )? {
                return Ok(SourceProblemContext {
                    problem_id: row.get(0),
                    revision: row.get(1),
                    title: row.get(2),
                    statement: row.get(3),
                    difficulty: parse_difficulty(&row.get::<_, String>(4)),
                    tags: row.get(5),
                });
            }
        }
        Err(IntelligenceError::NotFound.into())
    }

    pub fn find_problem_variants(
        &mut self,
        viewer: &Principal,
        problem_id: &str,
        limit: usize,
    ) -> Result<ProblemVariantsResponse> {
        let limit = limit.clamp(1, 12);
        let src = self.load_source_problem_context(viewer, problem_id)?;
        let src_tags: BTreeSet<String> = src
            .tags
            .iter()
            .map(|t| t.trim().to_owned())
            .filter(|t| !t.is_empty())
            .collect();
        let src_diff_str = match src.difficulty {
            Difficulty::Unrated => "unrated",
            Difficulty::Introductory => "introductory",
            Difficulty::Basic => "basic",
            Difficulty::Intermediate => "intermediate",
            Difficulty::Advanced => "advanced",
            Difficulty::Challenge => "challenge",
            Difficulty::Elite => "elite",
            Difficulty::Extreme => "extreme",
        };
        let src_rank = difficulty_rank(src_diff_str);

        let rows = self.client.query(
            "WITH my_solved AS (
                 SELECT DISTINCT s.problem_id
                 FROM public.codenexus_v2_submissions s
                 JOIN public.codenexus_v2_all_tasks t ON t.submission_id = s.id
                 WHERE s.learner_id = $1 AND s.class_id IS NULL AND s.contest_id IS NULL
                   AND t.result = '\"accepted\"'::jsonb
                 UNION
                 SELECT DISTINCT problem_id
                 FROM public.codenexus_v2_legacy_receipts
                 WHERE owner = $1 AND confirmed_public_ac
             )
             SELECT c.problem_id, c.title, c.difficulty, c.tags,
                    (ms.problem_id IS NOT NULL) AS solved
             FROM public.codenexus_v2_visible_catalog c
             LEFT JOIN my_solved ms ON ms.problem_id = c.problem_id
             WHERE c.problem_id <> $2
             ORDER BY c.problem_id COLLATE \"C\" ASC",
            &[&viewer.id(), &src.problem_id],
        )?;

        let mut scored: Vec<(i32, ProblemVariantItem)> = Vec::new();
        for row in rows {
            let pid: String = row.get(0);
            let title: String = row.get(1);
            let difficulty: String = row.get(2);
            let tags: Vec<String> = row.get(3);
            let solved: bool = row.get(4);
            let cand_tags: BTreeSet<String> = tags
                .iter()
                .map(|t| t.trim().to_owned())
                .filter(|t| !t.is_empty())
                .collect();
            let shared_tags: Vec<String> = src_tags.intersection(&cand_tags).cloned().collect();
            let delta = difficulty_rank(&difficulty) - src_rank;
            // Require at least one shared tag (or adjacent difficulty when source has no tags).
            if shared_tags.is_empty() && (!src_tags.is_empty() || delta.abs() > 1) {
                continue;
            }
            let union_len = src_tags.union(&cand_tags).count().max(1);
            let jaccard = (shared_tags.len() * 100) / union_len;
            let diff_bonus = match delta {
                0 => 30,
                1 => 28,
                -1 => 22,
                2 | -2 => 10,
                _ => 0,
            };
            let unsolved_bonus = if solved { 0 } else { 15 };
            let score = i32::try_from(jaccard).unwrap_or(0) + diff_bonus + unsolved_bonus;
            let delta_text = match delta {
                0 => "同档难度".to_owned(),
                d if d > 0 => format!("难度进阶 +{d}"),
                d => format!("难度夯实 {d}"),
            };
            let reason = if !shared_tags.is_empty() {
                format!("同知识点「{}」 · {delta_text}", shared_tags.join("、"))
            } else {
                format!("邻近难度变式 · {delta_text}")
            };
            scored.push((
                score,
                ProblemVariantItem {
                    problem_id: pid,
                    title,
                    difficulty,
                    tags,
                    shared_tags,
                    difficulty_delta: delta,
                    solved,
                    reason,
                },
            ));
        }

        scored.sort_by(|a, b| {
            b.0.cmp(&a.0)
                .then_with(|| a.1.difficulty_delta.abs().cmp(&b.1.difficulty_delta.abs()))
                .then_with(|| a.1.problem_id.cmp(&b.1.problem_id))
        });
        scored.truncate(limit);

        Ok(ProblemVariantsResponse {
            source_problem_id: src.problem_id,
            source_title: src.title,
            source_difficulty: src_diff_str.to_owned(),
            source_tags: src.tags,
            variants: scored.into_iter().map(|(_, v)| v).collect(),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn normalizes_compiler_diagnostics_deterministically() {
        let a = "submission.py:4:12: SyntaxError: expected ':'";
        let b = "submission.py:19:3: SyntaxError: expected ':'";
        assert_eq!(
            normalize_compiler_signature(a),
            normalize_compiler_signature(b)
        );
        let cpp1 = "submission.cpp:8:5: error: 'cnt' was not declared in this scope";
        let cpp2 = "submission.cpp:22:9: error: 'total' was not declared in this scope";
        assert_eq!(
            normalize_compiler_signature(cpp1),
            normalize_compiler_signature(cpp2)
        );
    }

    #[test]
    fn clusters_similar_buggy_submissions_and_separates_distinct_errors() {
        let buggy_loop_a =
            "n = int(input())\nans = 0\nfor i in range(n):\n    ans += i\nprint(ans)\n";
        let buggy_loop_b =
            "m = int(input())\nsum_val = 0\nfor k in range(m):\n    sum_val += k\nprint(sum_val)\n";
        let distinct_tle =
            "n = int(input())\nwhile True:\n    if n < 0:\n        break\nprint(n)\n";
        let set = ErrorClusterSnapshotSet {
            scope_kind: "assignment".to_owned(),
            scope_label: "Class 1 / A1".to_owned(),
            problem_id: "P1001".to_owned(),
            revision: "v1".to_owned(),
            problem_title: "Sum 1..N".to_owned(),
            problem_difficulty: "basic".to_owned(),
            problem_tags: vec!["循环".to_owned()],
            problem_statement: "Compute 1+2+...+n".to_owned(),
            time_limit_ms: 1000,
            memory_limit_mib: 128,
            enrolled_count: 5,
            submitted_count: 5,
            accepted_count: 2,
            avg_score_bp: 4000,
            total_failing_submissions: 4,
            references: vec![SavedReference {
                language: SimLanguage::Python,
                source: "n = int(input())\nprint(n * (n + 1) // 2)\n".to_owned(),
            }],
            failing_students: vec![
                FailingStudentSnapshot {
                    submission_id: "s1".to_owned(),
                    language: "python3".to_owned(),
                    verdict: "wrong_answer".to_owned(),
                    score_basis_points: 0,
                    source: buggy_loop_a.to_owned(),
                    first_failing_case: Some(2),
                    first_failing_group: Some(1),
                    compiler_signature: None,
                },
                FailingStudentSnapshot {
                    submission_id: "s2".to_owned(),
                    language: "python3".to_owned(),
                    verdict: "wrong_answer".to_owned(),
                    score_basis_points: 0,
                    source: buggy_loop_b.to_owned(),
                    first_failing_case: Some(2),
                    first_failing_group: Some(1),
                    compiler_signature: None,
                },
                FailingStudentSnapshot {
                    submission_id: "s3".to_owned(),
                    language: "python3".to_owned(),
                    verdict: "time_limit_exceeded".to_owned(),
                    score_basis_points: 0,
                    source: distinct_tle.to_owned(),
                    first_failing_case: Some(3),
                    first_failing_group: Some(1),
                    compiler_signature: None,
                },
            ],
        };

        let report = compute_error_clusters(&set);
        assert_eq!(report.summary.failing_student_count, 3);
        assert_eq!(report.clusters.len(), 2);
        assert_eq!(report.clusters[0].student_count, 2);
        assert_eq!(report.clusters[0].first_failing_case, Some(2));
        assert_eq!(report.clusters[1].student_count, 1);
        assert_eq!(report.clusters[1].verdict, "time_limit_exceeded");

        let md = render_deterministic_review_kit_markdown(&set, &report, &[], None);
        assert!(md.contains("讲评教案：Sum 1..N"));
        assert!(md.contains("共 2 人"));
        assert!(md.contains("n * (n + 1) // 2"));
    }
}
