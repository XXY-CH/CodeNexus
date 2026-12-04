-- Invalid payloads carry a NULL key so they can be authenticated without writing.
WITH requests AS MATERIALIZED (
    SELECT r.*, a.id AS owner, public.codenexus_v2_language_enabled(r.lang) AS enabled,
           'practice-' || translate(encode(sha256(convert_to(a.id,'UTF8') || '\x00'::bytea ||
               convert_to(r.key,'UTF8')), 'base64'), '+/=', '-_') AS id
    FROM unnest($1::bytea[], $2::text[], $3::text[], $4::text[], $5::text[], $6::bytea[])
         WITH ORDINALITY AS r(token, key, problem, revision, lang, source, ord)
    LEFT JOIN public.codenexus_v2_sessions s ON s.token_digest=r.token AND s.expires_at>statement_timestamp()
    LEFT JOIN public.codenexus_v2_accounts a ON a.id=s.account_id AND a.enabled
), candidates AS (
    SELECT DISTINCT ON (r.id COLLATE "C") r.* FROM requests r
    JOIN public.codenexus_v2_visible_catalog c ON c.problem_id=r.problem AND c.revision=r.revision
    WHERE r.id IS NOT NULL AND r.enabled ORDER BY r.id COLLATE "C", r.ord
), inserted AS (
    INSERT INTO public.codenexus_v2_submissions(id,learner_id,problem_id,revision,received_at,source,language)
    SELECT id,owner,problem,revision,floor(extract(epoch FROM statement_timestamp()))::bigint,source,lang
    FROM candidates ORDER BY id COLLATE "C" ON CONFLICT(id) DO NOTHING RETURNING id,language
), python_tasks AS (
    INSERT INTO public.codenexus_v2_tasks(submission_id) SELECT id FROM inserted WHERE language='python3'
), cpp_tasks AS (
    INSERT INTO public.codenexus_v2_cpp_tasks(submission_id) SELECT id FROM inserted WHERE language='cpp'
)
SELECT r.owner, r.id, (i.id IS NOT NULL AND c.ord = r.ord) IS TRUE AS created, r.enabled
FROM requests r LEFT JOIN candidates c ON c.id=r.id LEFT JOIN inserted i ON i.id=r.id ORDER BY r.ord
