//! G2: Curated Training Tracks (sequential stage unlocking + progress) and
//! Problem Media Asset Hosting (strict magic-byte image validation, zero SVG/HTML).

use std::collections::{HashMap, HashSet};

use base64::{engine::general_purpose::URL_SAFE_NO_PAD, Engine};
use rand_core::{OsRng, RngCore};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

use super::{Result, Store};
use crate::identity::{Principal, Role};

pub const MAX_MEDIA_BYTES: usize = 2 * 1024 * 1024;
const MAX_STAGES_PER_TRACK: usize = 20;
const MAX_PROBLEMS_PER_STAGE: usize = 50;

#[derive(Debug)]
pub enum TrackMediaError {
    Forbidden,
    Invalid(&'static str),
    NotFound,
}

impl std::fmt::Display for TrackMediaError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Forbidden => f.write_str("forbidden"),
            Self::Invalid(msg) => f.write_str(msg),
            Self::NotFound => f.write_str("not_found"),
        }
    }
}

impl std::error::Error for TrackMediaError {}

#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TrackStageInput {
    pub title: String,
    #[serde(default)]
    pub description: String,
    pub problem_ids: Vec<String>,
    #[serde(default = "default_required_pass")]
    pub required_pass_count: i32,
}

fn default_required_pass() -> i32 {
    1
}

#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TrainingTrackInput {
    pub track_id: String,
    pub title: String,
    #[serde(default)]
    pub description: String,
    #[serde(default = "default_band")]
    pub difficulty_band: String,
    #[serde(default)]
    pub is_official: bool,
    #[serde(default = "default_published")]
    pub published: bool,
    pub stages: Vec<TrackStageInput>,
}

fn default_band() -> String {
    "general".to_owned()
}
fn default_published() -> bool {
    true
}

#[derive(Debug, Clone, Serialize)]
pub struct TrainingTrackSummary {
    pub track_id: String,
    pub title: String,
    pub description: String,
    pub difficulty_band: String,
    pub author_id: String,
    pub is_official: bool,
    pub published: bool,
    pub stage_count: usize,
    pub problem_count: usize,
    pub solved_count: usize,
    pub updated_at: i64,
}

#[derive(Debug, Clone, Serialize)]
pub struct TrackProblemItem {
    pub problem_id: String,
    pub title: String,
    pub difficulty: String,
    pub solved: bool,
}

#[derive(Debug, Clone, Serialize)]
pub struct TrackStageDetail {
    pub position: i32,
    pub title: String,
    pub description: String,
    pub required_pass_count: i32,
    pub unlocked: bool,
    pub completed: bool,
    pub solved_count: usize,
    pub total_count: usize,
    pub problems: Vec<TrackProblemItem>,
}

#[derive(Debug, Clone, Serialize)]
pub struct TrainingTrackDetail {
    pub track_id: String,
    pub title: String,
    pub description: String,
    pub difficulty_band: String,
    pub author_id: String,
    pub is_official: bool,
    pub published: bool,
    pub total_problems: usize,
    pub solved_problems: usize,
    pub created_at: i64,
    pub updated_at: i64,
    pub stages: Vec<TrackStageDetail>,
}

#[derive(Debug, Clone, Serialize)]
pub struct MediaAssetMeta {
    pub media_id: String,
    pub url: String,
    pub content_type: String,
    pub size_bytes: usize,
    pub sha256: String,
    pub markdown: String,
}

/// Strictly detect raster image MIME type solely from file magic bytes.
/// Blocks SVG, HTML, JS, PDF, and arbitrary binary payloads.
pub fn detect_image_content_type(bytes: &[u8]) -> Option<&'static str> {
    if bytes.len() < 12 || bytes.len() > MAX_MEDIA_BYTES {
        return None;
    }
    if bytes.starts_with(&[0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A]) {
        return Some("image/png");
    }
    if bytes.starts_with(&[0xFF, 0xD8, 0xFF]) {
        return Some("image/jpeg");
    }
    if bytes.starts_with(b"GIF87a") || bytes.starts_with(b"GIF89a") {
        return Some("image/gif");
    }
    if bytes.starts_with(b"RIFF") && &bytes[8..12] == b"WEBP" {
        return Some("image/webp");
    }
    None
}

fn valid_track_slug(slug: &str) -> bool {
    !slug.is_empty()
        && slug.len() <= 64
        && slug
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_'))
}

fn load_viewer_solved_set(
    client: &mut postgres::Client,
    viewer: Option<&Principal>,
) -> Result<HashSet<String>> {
    let Some(v) = viewer else {
        return Ok(HashSet::new());
    };
    let rows = client.query(
        "SELECT DISTINCT s.problem_id
         FROM public.codenexus_v2_submissions s
         JOIN public.codenexus_v2_all_tasks t ON t.submission_id = s.id
         WHERE s.learner_id = $1
           AND s.class_id IS NULL
           AND s.contest_id IS NULL
           AND t.result = '\"accepted\"'::jsonb",
        &[&v.id()],
    )?;
    Ok(rows.into_iter().map(|r| r.get(0)).collect())
}

impl Store {
    pub fn list_training_tracks(
        &mut self,
        viewer: Option<&Principal>,
    ) -> Result<Vec<TrainingTrackSummary>> {
        let solved = load_viewer_solved_set(&mut self.client, viewer)?;
        let is_teacher = viewer.is_some_and(|v| v.role() == Role::Teacher);
        let viewer_id = viewer.map(|v| v.id()).unwrap_or("");
        let tracks = self.client.query(
            "SELECT track_id, title, description, difficulty_band, author_id,
                    is_official, published, updated_at
             FROM public.codenexus_v2_training_tracks
             WHERE published = true OR ($1 AND author_id = $2)
             ORDER BY is_official DESC, updated_at DESC, track_id ASC
             LIMIT 100",
            &[&is_teacher, &viewer_id],
        )?;
        let stage_rows = self.client.query(
            "SELECT track_id, problem_ids FROM public.codenexus_v2_track_stages
             ORDER BY track_id ASC, position ASC",
            &[],
        )?;
        let mut stages_by_track: HashMap<String, Vec<Vec<String>>> = HashMap::new();
        for row in stage_rows {
            let tid: String = row.get(0);
            let pids: Vec<String> = row.get(1);
            stages_by_track.entry(tid).or_default().push(pids);
        }

        let mut out = Vec::with_capacity(tracks.len());
        for row in tracks {
            let track_id: String = row.get(0);
            let stages = stages_by_track.remove(&track_id).unwrap_or_default();
            let stage_count = stages.len();
            let mut uniq: HashSet<&str> = HashSet::new();
            let mut solved_count = 0usize;
            for stage in &stages {
                for pid in stage {
                    if uniq.insert(pid.as_str()) && solved.contains(pid) {
                        solved_count += 1;
                    }
                }
            }
            out.push(TrainingTrackSummary {
                track_id,
                title: row.get(1),
                description: row.get(2),
                difficulty_band: row.get(3),
                author_id: row.get(4),
                is_official: row.get(5),
                published: row.get(6),
                stage_count,
                problem_count: uniq.len(),
                solved_count,
                updated_at: row.get(7),
            });
        }
        Ok(out)
    }

    pub fn get_training_track(
        &mut self,
        viewer: Option<&Principal>,
        track_id: &str,
    ) -> Result<Option<TrainingTrackDetail>> {
        if !valid_track_slug(track_id) {
            return Ok(None);
        }
        let is_teacher = viewer.is_some_and(|v| v.role() == Role::Teacher);
        let viewer_id = viewer.map(|v| v.id()).unwrap_or("");
        let Some(row) = self.client.query_opt(
            "SELECT track_id, title, description, difficulty_band, author_id,
                    is_official, published, created_at, updated_at
             FROM public.codenexus_v2_training_tracks
             WHERE track_id = $1 AND (published = true OR ($2 AND author_id = $3))",
            &[&track_id, &is_teacher, &viewer_id],
        )?
        else {
            return Ok(None);
        };

        let solved = load_viewer_solved_set(&mut self.client, viewer)?;
        let stage_rows = self.client.query(
            "SELECT position, title, description, problem_ids, required_pass_count
             FROM public.codenexus_v2_track_stages
             WHERE track_id = $1
             ORDER BY position ASC",
            &[&track_id],
        )?;

        let mut all_pids: Vec<String> = Vec::new();
        for s in &stage_rows {
            let pids: Vec<String> = s.get(3);
            all_pids.extend(pids);
        }
        let mut catalog_meta: HashMap<String, (String, String)> = HashMap::new();
        if !all_pids.is_empty() {
            let meta_rows = self.client.query(
                "SELECT problem_id, title, difficulty
                 FROM public.codenexus_v2_visible_catalog
                 WHERE problem_id = ANY($1)",
                &[&all_pids],
            )?;
            for m in meta_rows {
                catalog_meta.insert(m.get(0), (m.get(1), m.get(2)));
            }
        }

        let mut stages = Vec::with_capacity(stage_rows.len());
        let mut prev_completed = true;
        let mut uniq_total: HashSet<String> = HashSet::new();
        let mut uniq_solved: HashSet<String> = HashSet::new();

        for s in stage_rows {
            let position: i32 = s.get(0);
            let title: String = s.get(1);
            let description: String = s.get(2);
            let pids: Vec<String> = s.get(3);
            let req_pass: i32 = s.get(4);
            let unlocked = is_teacher || position == 1 || prev_completed;
            let mut stage_solved = 0usize;
            let mut problems = Vec::with_capacity(pids.len());
            for pid in pids {
                let is_solved = solved.contains(&pid);
                if is_solved {
                    stage_solved += 1;
                    uniq_solved.insert(pid.clone());
                }
                uniq_total.insert(pid.clone());
                let (ptitle, pdiff) = catalog_meta
                    .get(&pid)
                    .cloned()
                    .unwrap_or_else(|| (pid.clone(), "unrated".to_owned()));
                problems.push(TrackProblemItem {
                    problem_id: pid,
                    title: ptitle,
                    difficulty: pdiff,
                    solved: is_solved,
                });
            }
            let effective_req = usize::try_from(req_pass.max(0))
                .unwrap_or(0)
                .min(problems.len());
            let completed =
                stage_solved >= effective_req && (!problems.is_empty() || effective_req == 0);
            prev_completed = prev_completed && completed;
            stages.push(TrackStageDetail {
                position,
                title,
                description,
                required_pass_count: req_pass,
                unlocked,
                completed,
                solved_count: stage_solved,
                total_count: problems.len(),
                problems,
            });
        }

        Ok(Some(TrainingTrackDetail {
            track_id: row.get(0),
            title: row.get(1),
            description: row.get(2),
            difficulty_band: row.get(3),
            author_id: row.get(4),
            is_official: row.get(5),
            published: row.get(6),
            total_problems: uniq_total.len(),
            solved_problems: uniq_solved.len(),
            created_at: row.get(7),
            updated_at: row.get(8),
            stages,
        }))
    }

    pub fn upsert_training_track(
        &mut self,
        teacher: &Principal,
        input: &TrainingTrackInput,
    ) -> Result<TrainingTrackDetail> {
        if teacher.role() != Role::Teacher {
            return Err(TrackMediaError::Forbidden.into());
        }
        let slug = input.track_id.trim();
        let title = input.title.trim();
        let desc = input.description.trim();
        let band = input.difficulty_band.trim();
        if !valid_track_slug(slug)
            || title.is_empty()
            || title.len() > 160
            || title.contains('\0')
            || desc.len() > 4000
            || desc.contains('\0')
            || !matches!(
                band,
                "general" | "beginner" | "intermediate" | "advanced" | "competition"
            )
            || input.stages.is_empty()
            || input.stages.len() > MAX_STAGES_PER_TRACK
        {
            return Err(TrackMediaError::Invalid("invalid training track definition").into());
        }
        for stage in &input.stages {
            let stitle = stage.title.trim();
            if stitle.is_empty()
                || stitle.len() > 160
                || stitle.contains('\0')
                || stage.description.len() > 2000
                || stage.description.contains('\0')
                || stage.problem_ids.is_empty()
                || stage.problem_ids.len() > MAX_PROBLEMS_PER_STAGE
                || stage.required_pass_count < 0
                || stage
                    .problem_ids
                    .iter()
                    .any(|p| p.trim().is_empty() || p.len() > 128 || p.contains('\0'))
            {
                return Err(TrackMediaError::Invalid("invalid track stage definition").into());
            }
        }

        let mut tx = self.client.transaction()?;
        let is_site_op = tx
            .query_opt(
                "SELECT 1 FROM public.codenexus_v2_site_operators WHERE teacher_id = $1",
                &[&teacher.id()],
            )?
            .is_some();
        if let Some(existing) = tx.query_opt(
            "SELECT author_id FROM public.codenexus_v2_training_tracks WHERE track_id = $1 FOR UPDATE",
            &[&slug],
        )? {
            let owner: String = existing.get(0);
            if owner != teacher.id() && !is_site_op {
                return Err(TrackMediaError::Forbidden.into());
            }
        }
        let official = input.is_official && is_site_op;
        tx.execute(
            "INSERT INTO public.codenexus_v2_training_tracks
                 (track_id, title, description, difficulty_band, author_id, is_official, published)
             VALUES ($1, $2, $3, $4, $5, $6, $7)
             ON CONFLICT (track_id) DO UPDATE SET
                 title = EXCLUDED.title,
                 description = EXCLUDED.description,
                 difficulty_band = EXCLUDED.difficulty_band,
                 is_official = EXCLUDED.is_official,
                 published = EXCLUDED.published,
                 updated_at = floor(extract(epoch FROM statement_timestamp()))::bigint",
            &[
                &slug,
                &title,
                &desc,
                &band,
                &teacher.id(),
                &official,
                &input.published,
            ],
        )?;
        tx.execute(
            "DELETE FROM public.codenexus_v2_track_stages WHERE track_id = $1",
            &[&slug],
        )?;
        for (idx, stage) in input.stages.iter().enumerate() {
            let pos = i32::try_from(idx + 1)?;
            let pids: Vec<String> = stage
                .problem_ids
                .iter()
                .map(|p| p.trim().to_owned())
                .collect();
            let req = stage.required_pass_count.min(i32::try_from(pids.len())?);
            tx.execute(
                "INSERT INTO public.codenexus_v2_track_stages
                     (track_id, position, title, description, problem_ids, required_pass_count)
                 VALUES ($1, $2, $3, $4, $5, $6)",
                &[
                    &slug,
                    &pos,
                    &stage.title.trim(),
                    &stage.description.trim(),
                    &pids,
                    &req,
                ],
            )?;
        }
        tx.commit()?;
        self.get_training_track(Some(teacher), slug)?
            .ok_or_else(|| TrackMediaError::NotFound.into())
    }

    pub fn delete_training_track(&mut self, teacher: &Principal, track_id: &str) -> Result<bool> {
        if teacher.role() != Role::Teacher {
            return Err(TrackMediaError::Forbidden.into());
        }
        if !valid_track_slug(track_id) {
            return Ok(false);
        }
        let is_site_op = self
            .client
            .query_opt(
                "SELECT 1 FROM public.codenexus_v2_site_operators WHERE teacher_id = $1",
                &[&teacher.id()],
            )?
            .is_some();
        let deleted = if is_site_op {
            self.client.execute(
                "DELETE FROM public.codenexus_v2_training_tracks WHERE track_id = $1",
                &[&track_id],
            )?
        } else {
            self.client.execute(
                "DELETE FROM public.codenexus_v2_training_tracks WHERE track_id = $1 AND author_id = $2",
                &[&track_id, &teacher.id()],
            )?
        };
        Ok(deleted > 0)
    }

    pub fn upload_media_asset(
        &mut self,
        teacher: &Principal,
        raw_bytes: &[u8],
    ) -> Result<MediaAssetMeta> {
        if teacher.role() != Role::Teacher {
            return Err(TrackMediaError::Forbidden.into());
        }
        if raw_bytes.is_empty() || raw_bytes.len() > MAX_MEDIA_BYTES {
            return Err(TrackMediaError::Invalid("image must be between 1 byte and 2 MiB").into());
        }
        let Some(content_type) = detect_image_content_type(raw_bytes) else {
            return Err(TrackMediaError::Invalid(
                "unsupported image format (only PNG, JPEG, GIF, and WEBP magic bytes are accepted)",
            )
            .into());
        };
        let mut digest = Sha256::new();
        digest.update(raw_bytes);
        let sha_hex: String = digest
            .finalize()
            .iter()
            .map(|b| format!("{b:02x}"))
            .collect();
        let mut rnd = [0u8; 12];
        OsRng.try_fill_bytes(&mut rnd)?;
        let ext = match content_type {
            "image/png" => "png",
            "image/jpeg" => "jpg",
            "image/gif" => "gif",
            _ => "webp",
        };
        let media_id = format!("{}.{ext}", URL_SAFE_NO_PAD.encode(rnd));
        let size_i32 = i32::try_from(raw_bytes.len())?;
        self.client.execute(
            "INSERT INTO public.codenexus_v2_media_assets
                 (media_id, uploader_id, content_type, bytes, size_bytes, sha256)
             VALUES ($1, $2, $3, $4, $5, $6)",
            &[
                &media_id,
                &teacher.id(),
                &content_type,
                &raw_bytes,
                &size_i32,
                &sha_hex,
            ],
        )?;
        let url = format!("/v2/media/{media_id}");
        Ok(MediaAssetMeta {
            media_id,
            markdown: format!("![diagram]({url})"),
            url,
            content_type: content_type.to_owned(),
            size_bytes: raw_bytes.len(),
            sha256: sha_hex,
        })
    }

    pub fn get_media_asset(&mut self, media_id: &str) -> Result<Option<(String, Vec<u8>)>> {
        if media_id.is_empty()
            || media_id.len() > 64
            || !media_id
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.'))
            || media_id.contains("..")
        {
            return Ok(None);
        }
        let row = self.client.query_opt(
            "SELECT content_type, bytes FROM public.codenexus_v2_media_assets WHERE media_id = $1",
            &[&media_id],
        )?;
        Ok(row.map(|r| (r.get(0), r.get(1))))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn detects_safe_raster_magic_bytes_and_blocks_svg_html() {
        let mut png = vec![0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A];
        png.extend_from_slice(&[0u8; 16]);
        assert_eq!(detect_image_content_type(&png), Some("image/png"));

        let mut jpg = vec![0xFF, 0xD8, 0xFF, 0xE0];
        jpg.extend_from_slice(&[0u8; 16]);
        assert_eq!(detect_image_content_type(&jpg), Some("image/jpeg"));

        let mut webp = b"RIFF\x24\x00\x00\x00WEBP".to_vec();
        webp.extend_from_slice(&[0u8; 8]);
        assert_eq!(detect_image_content_type(&webp), Some("image/webp"));

        let gif = b"GIF89a\x01\x00\x01\x00\x00\x00\x00";
        assert_eq!(detect_image_content_type(gif), Some("image/gif"));

        assert_eq!(
            detect_image_content_type(
                b"<svg xmlns='http://www.w3.org/2000/svg'><script>alert(1)</script></svg>"
            ),
            None
        );
        assert_eq!(
            detect_image_content_type(b"<html><body>xss</body></html>"),
            None
        );
    }
}
