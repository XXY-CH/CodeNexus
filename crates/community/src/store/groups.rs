use std::collections::{BTreeMap, BTreeSet};

use codenexus_core::{
    identity::Principal,
    progression::Difficulty,
    runtime::{
        store::{generate_random_code, lock_account_writes_tx},
        Result,
    },
};

use super::{
    push_notification_tx, valid_text, CollaborationError, CommunityStore, StudyGroupDetail,
    StudyGroupList, StudyGroupMember, StudyGroupSummary, MAX_GROUP_DESC_CHARS,
    MAX_GROUP_LIST_PROBLEMS, MAX_GROUP_LIST_TITLE_CHARS, MAX_GROUP_NAME_CHARS,
};

impl CommunityStore {
    pub fn list_my_groups(&mut self, actor: &Principal) -> Result<Vec<StudyGroupSummary>> {
        let rows = self.client.query(
            "SELECT g.group_id, g.name, g.description, g.owner_id, g.invite_code, m.role, g.created_at,
                    (SELECT count(*) FROM public.codenexus_v2_study_group_members gm WHERE gm.group_id = g.group_id)::bigint AS member_count,
                    (SELECT count(*) FROM public.codenexus_v2_study_group_lists gl WHERE gl.group_id = g.group_id)::bigint AS list_count
             FROM public.codenexus_v2_study_groups g
             JOIN public.codenexus_v2_study_group_members m
               ON m.group_id = g.group_id AND m.account_id = $1
             ORDER BY g.created_at DESC, g.group_id ASC",
            &[&actor.id()],
        )?;
        Ok(rows
            .into_iter()
            .map(|r| StudyGroupSummary {
                group_id: r.get(0),
                name: r.get(1),
                description: r.get(2),
                owner_id: r.get(3),
                invite_code: r.get(4),
                my_role: r.get(5),
                created_at: r.get(6),
                member_count: usize::try_from(r.get::<_, i64>(7).max(0)).unwrap_or(0),
                list_count: usize::try_from(r.get::<_, i64>(8).max(0)).unwrap_or(0),
            })
            .collect())
    }

    pub fn create_study_group(
        &mut self,
        actor: &Principal,
        name: &str,
        description: &str,
    ) -> Result<StudyGroupSummary> {
        let name = name.trim();
        let description = description.trim();
        if !valid_text(name, MAX_GROUP_NAME_CHARS, false)
            || !valid_text(description, MAX_GROUP_DESC_CHARS, true)
        {
            return Err(CollaborationError::InvalidInput("invalid_group").into());
        }
        let mut tx = self.client.transaction()?;
        lock_account_writes_tx(&mut tx, actor.id())?;
        let owned_count: i64 = tx
            .query_one(
                "SELECT count(*) FROM public.codenexus_v2_study_groups WHERE owner_id = $1",
                &[&actor.id()],
            )?
            .get(0);
        if owned_count >= 20 {
            return Err(CollaborationError::Conflict("group_limit_exceeded").into());
        }
        let group_id = generate_random_code("grp-", 10)?.to_ascii_lowercase();
        let invite_code = generate_random_code("GRP-", 8)?;
        let row = tx.query_one(
            "INSERT INTO public.codenexus_v2_study_groups (group_id, name, description, owner_id, invite_code)
             VALUES ($1, $2, $3, $4, $5)
             RETURNING created_at",
            &[&group_id, &name, &description, &actor.id(), &invite_code],
        )?;
        let created_at: i64 = row.get(0);
        tx.execute(
            "INSERT INTO public.codenexus_v2_study_group_members (group_id, account_id, role)
             VALUES ($1, $2, 'owner')",
            &[&group_id, &actor.id()],
        )?;
        tx.commit()?;
        Ok(StudyGroupSummary {
            group_id,
            name: name.to_owned(),
            description: description.to_owned(),
            owner_id: actor.id().to_owned(),
            invite_code,
            my_role: "owner".to_owned(),
            member_count: 1,
            list_count: 0,
            created_at,
        })
    }

    pub fn join_study_group(
        &mut self,
        actor: &Principal,
        invite_code: &str,
    ) -> Result<StudyGroupSummary> {
        let code = invite_code.trim().to_ascii_uppercase();
        if code.is_empty() || code.len() > 32 || code.contains('\0') {
            return Err(CollaborationError::InvalidInput("invalid_invite_code").into());
        }
        let mut tx = self.client.transaction()?;
        let row = tx.query_opt(
            "SELECT group_id, name, description, owner_id, invite_code, created_at
             FROM public.codenexus_v2_study_groups
             WHERE upper(invite_code) = $1 FOR UPDATE",
            &[&code],
        )?;
        let Some(g_row) = row else {
            return Err(CollaborationError::NotFound.into());
        };
        let group_id: String = g_row.get(0);
        let owner_id: String = g_row.get(3);
        let group_name: String = g_row.get(1);
        if tx
            .query_opt(
                "SELECT 1 FROM public.codenexus_v2_study_group_members
             WHERE group_id = $1 AND account_id <> $2 OFFSET 199 LIMIT 1",
                &[&group_id, &actor.id()],
            )?
            .is_some()
        {
            return Err(CollaborationError::Conflict("group_full").into());
        }
        let inserted = tx.execute(
            "INSERT INTO public.codenexus_v2_study_group_members (group_id, account_id, role)
             VALUES ($1, $2, 'member')
             ON CONFLICT (group_id, account_id) DO NOTHING",
            &[&group_id, &actor.id()],
        )?;
        if inserted == 1 && owner_id != actor.id() {
            let title = format!("{} 加入了学习小组「{}」", actor.id(), group_name);
            let link = format!("#view=community&tab=groups&group={group_id}");
            push_notification_tx(&mut tx, &owner_id, "group_join", &title, "", &link)?;
        }
        let my_role: String = tx
            .query_one(
                "SELECT role FROM public.codenexus_v2_study_group_members
                 WHERE group_id = $1 AND account_id = $2",
                &[&group_id, &actor.id()],
            )?
            .get(0);
        let member_count: i64 = tx
            .query_one(
                "SELECT count(*) FROM public.codenexus_v2_study_group_members WHERE group_id = $1",
                &[&group_id],
            )?
            .get(0);
        let list_count: i64 = tx
            .query_one(
                "SELECT count(*) FROM public.codenexus_v2_study_group_lists WHERE group_id = $1",
                &[&group_id],
            )?
            .get(0);
        tx.commit()?;
        Ok(StudyGroupSummary {
            group_id,
            name: group_name,
            description: g_row.get(2),
            owner_id,
            invite_code: g_row.get(4),
            my_role,
            member_count: usize::try_from(member_count.max(0)).unwrap_or(0),
            list_count: usize::try_from(list_count.max(0)).unwrap_or(0),
            created_at: g_row.get(5),
        })
    }

    pub fn study_group_detail(
        &mut self,
        actor: &Principal,
        group_id: &str,
    ) -> Result<Option<StudyGroupDetail>> {
        if group_id.trim().is_empty() || group_id.len() > 64 || group_id.contains('\0') {
            return Ok(None);
        }
        let head = self.client.query_opt(
            "SELECT g.group_id, g.name, g.description, g.owner_id, g.invite_code, m.role, g.created_at
             FROM public.codenexus_v2_study_groups g
             JOIN public.codenexus_v2_study_group_members m
               ON m.group_id = g.group_id AND m.account_id = $2
             WHERE g.group_id = $1",
            &[&group_id, &actor.id()],
        )?;
        let Some(h) = head else {
            return Ok(None);
        };

        let list_rows = self.client.query(
            "SELECT id, group_id, title, problem_ids, created_by, created_at
             FROM public.codenexus_v2_study_group_lists
             WHERE group_id = $1
             ORDER BY created_at DESC, id DESC LIMIT 100",
            &[&group_id],
        )?;
        let mut all_list_problems: BTreeSet<String> = BTreeSet::new();
        let lists: Vec<StudyGroupList> = list_rows
            .into_iter()
            .map(|r| {
                let pids: Vec<String> = r.get(3);
                for p in &pids {
                    all_list_problems.insert(p.clone());
                }
                StudyGroupList {
                    id: r.get(0),
                    group_id: r.get(1),
                    title: r.get(2),
                    problem_ids: pids,
                    created_by: r.get(4),
                    created_at: r.get(5),
                }
            })
            .collect();

        let member_rows = self.client.query(
            "SELECT m.account_id,
                    COALESCE(NULLIF(rn.display_name, ''), m.account_id) AS display_name,
                    m.role, m.joined_at
             FROM public.codenexus_v2_study_group_members m
             LEFT JOIN public.codenexus_v2_community_proj_ranking_names rn ON rn.account_id = m.account_id
             WHERE m.group_id = $1
             ORDER BY m.joined_at ASC, m.account_id ASC LIMIT 200",
            &[&group_id],
        )?;
        let member_ids: Vec<String> = member_rows.iter().map(|r| r.get::<_, String>(0)).collect();

        let solve_rows = self.client.query(
            "SELECT DISTINCT e.owner, e.problem_id, c.difficulty
             FROM public.codenexus_v2_community_proj_practice_evidence e
             JOIN public.codenexus_v2_community_proj_visible_catalog c ON c.problem_id = e.problem_id
             WHERE e.owner = ANY($1) AND e.solved",
            &[&member_ids],
        )?;
        let mut stats: BTreeMap<String, (usize, u64, usize)> = BTreeMap::new();
        for sr in solve_rows {
            let owner: String = sr.get(0);
            let pid: String = sr.get(1);
            let diff: String = sr.get(2);
            let pts = Difficulty::from_key(&diff).map_or(0, Difficulty::practice_points);
            let entry = stats.entry(owner).or_insert((0, 0, 0));
            entry.0 += 1;
            entry.1 += pts;
            if all_list_problems.contains(&pid) {
                entry.2 += 1;
            }
        }

        let mut members: Vec<StudyGroupMember> = member_rows
            .into_iter()
            .map(|r| {
                let aid: String = r.get(0);
                let (public_solved, practice_score, list_solved) =
                    stats.get(&aid).copied().unwrap_or((0, 0, 0));
                StudyGroupMember {
                    account_id: aid,
                    display_name: r.get(1),
                    role: r.get(2),
                    joined_at: r.get(3),
                    public_solved,
                    practice_score,
                    list_solved,
                }
            })
            .collect();
        members.sort_by(|a, b| {
            b.list_solved
                .cmp(&a.list_solved)
                .then_with(|| b.practice_score.cmp(&a.practice_score))
                .then_with(|| b.public_solved.cmp(&a.public_solved))
                .then_with(|| a.account_id.cmp(&b.account_id))
        });

        let summary = StudyGroupSummary {
            group_id: h.get(0),
            name: h.get(1),
            description: h.get(2),
            owner_id: h.get(3),
            invite_code: h.get(4),
            my_role: h.get(5),
            member_count: members.len(),
            list_count: lists.len(),
            created_at: h.get(6),
        };
        Ok(Some(StudyGroupDetail {
            group: summary,
            members,
            lists,
            total_list_problems: all_list_problems.len(),
        }))
    }

    pub fn create_study_group_list(
        &mut self,
        actor: &Principal,
        group_id: &str,
        title: &str,
        problem_ids: &[String],
    ) -> Result<StudyGroupList> {
        let title = title.trim();
        if group_id.trim().is_empty()
            || !valid_text(title, MAX_GROUP_LIST_TITLE_CHARS, false)
            || problem_ids.is_empty()
            || problem_ids.len() > MAX_GROUP_LIST_PROBLEMS
        {
            return Err(CollaborationError::InvalidInput("invalid_group_list").into());
        }
        let mut deduped: Vec<String> = Vec::new();
        let mut seen: BTreeSet<String> = BTreeSet::new();
        for raw in problem_ids {
            let p = raw.trim();
            if p.is_empty() || p.len() > 256 || p.contains('\0') {
                return Err(CollaborationError::InvalidInput("invalid_group_list").into());
            }
            if seen.insert(p.to_owned()) {
                deduped.push(p.to_owned());
            }
        }
        let mut tx = self.client.transaction()?;
        tx.query_opt(
            "SELECT 1 FROM public.codenexus_v2_study_groups WHERE group_id = $1 FOR UPDATE",
            &[&group_id],
        )?;
        let is_member = tx
            .query_opt(
                "SELECT 1 FROM public.codenexus_v2_study_group_members
                 WHERE group_id = $1 AND account_id = $2",
                &[&group_id, &actor.id()],
            )?
            .is_some();
        if !is_member {
            return Err(CollaborationError::NotFound.into());
        }
        if tx
            .query_opt(
                "SELECT 1 FROM public.codenexus_v2_study_group_lists WHERE group_id = $1 OFFSET 99 LIMIT 1",
                &[&group_id],
            )?
            .is_some()
        {
            return Err(CollaborationError::Conflict("group_list_limit_exceeded").into());
        }
        let valid_rows = tx.query(
            "SELECT problem_id FROM public.codenexus_v2_community_proj_visible_catalog
             WHERE problem_id = ANY($1)",
            &[&deduped],
        )?;
        let valid_set: BTreeSet<String> = valid_rows.into_iter().map(|r| r.get(0)).collect();
        if valid_set.len() != deduped.len() {
            return Err(CollaborationError::InvalidInput("invalid_group_list_problems").into());
        }
        let row = tx.query_one(
            "INSERT INTO public.codenexus_v2_study_group_lists (group_id, title, problem_ids, created_by)
             VALUES ($1, $2, $3, $4)
             RETURNING id, created_at",
            &[&group_id, &title, &deduped, &actor.id()],
        )?;
        tx.commit()?;
        Ok(StudyGroupList {
            id: row.get(0),
            group_id: group_id.to_owned(),
            title: title.to_owned(),
            problem_ids: deduped,
            created_by: actor.id().to_owned(),
            created_at: row.get(1),
        })
    }

    pub fn delete_study_group_list(
        &mut self,
        actor: &Principal,
        group_id: &str,
        list_id: i64,
    ) -> Result<bool> {
        if list_id <= 0 {
            return Ok(false);
        }
        let mut tx = self.client.transaction()?;
        let role_row = tx.query_opt(
            "SELECT role FROM public.codenexus_v2_study_group_members
             WHERE group_id = $1 AND account_id = $2",
            &[&group_id, &actor.id()],
        )?;
        let Some(role_r) = role_row else {
            return Err(CollaborationError::NotFound.into());
        };
        let role: String = role_r.get(0);
        let deleted = tx.execute(
            "DELETE FROM public.codenexus_v2_study_group_lists
             WHERE id = $1 AND group_id = $2
               AND ($3 IN ('owner', 'admin') OR created_by = $4)",
            &[&list_id, &group_id, &role, &actor.id()],
        )?;
        tx.commit()?;
        Ok(deleted == 1)
    }

    pub fn leave_study_group(&mut self, actor: &Principal, group_id: &str) -> Result<bool> {
        let mut tx = self.client.transaction()?;
        tx.query_opt(
            "SELECT 1 FROM public.codenexus_v2_study_groups WHERE group_id = $1 FOR UPDATE",
            &[&group_id],
        )?;
        let role_row = tx.query_opt(
            "SELECT role FROM public.codenexus_v2_study_group_members
             WHERE group_id = $1 AND account_id = $2 FOR UPDATE",
            &[&group_id, &actor.id()],
        )?;
        let Some(r) = role_row else {
            return Ok(false);
        };
        let role: String = r.get(0);
        if role == "owner" {
            let member_count: i64 = tx
                .query_one(
                    "SELECT count(*) FROM public.codenexus_v2_study_group_members WHERE group_id = $1",
                    &[&group_id],
                )?
                .get(0);
            if member_count > 1 {
                return Err(
                    CollaborationError::Conflict("owner_cannot_leave_nonempty_group").into(),
                );
            }
            tx.execute(
                "DELETE FROM public.codenexus_v2_study_groups WHERE group_id = $1",
                &[&group_id],
            )?;
        } else {
            tx.execute(
                "DELETE FROM public.codenexus_v2_study_group_members
                 WHERE group_id = $1 AND account_id = $2",
                &[&group_id, &actor.id()],
            )?;
        }
        tx.commit()?;
        Ok(true)
    }
}
