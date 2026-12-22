-- What gym and journal hold in production, counted for their move to services of their own. Each heading names what its
-- numbers decide, by section of gym-service.md and journal-service.md (docs/foundation). ops-gym-journal-census.yml runs
-- this and seals what it prints; backend/deploy/README.md says how to run it and open the result.
--
-- It prints counts and app versions alone, no name, text, id or time of a person. An error prints its SQLSTATE alone: a
-- message can quote a value, and the workflow's log is public. It reads one snapshot as a role that can only read, and
-- gives up rather than hold anyone up.

\set QUIET on
\set ON_ERROR_STOP on
\set VERBOSITY sqlstate
\pset tuples_only on
\pset format unaligned
\pset pager off

set session characteristics as transaction isolation level repeatable read, read only;
set role pg_read_all_data;
set statement_timeout = '30s';
set lock_timeout = '2s';
set idle_in_transaction_session_timeout = '10s';
set jit = off;
set max_parallel_workers_per_gather = 0;

begin;

select now_ms, now_ms + 300000 as latest_ms,
  now_ms - 7 * day_ms as days_7_ago, now_ms - 28 * day_ms as days_28_ago,
  now_ms - 30 * day_ms as days_30_ago, now_ms - 90 * day_ms as days_90_ago
from (select (extract(epoch from now()) * 1000)::bigint as now_ms, 86400000::bigint as day_ms) as clock \gset

\set minted_id '^[A-Za-z0-9_-]{8,64}$'
\set movement_id '^[A-Za-z0-9_-]{1,64}$'
\set day_id '^[0-9]{4}-[0-9]{2}-[0-9]{2}$'

-- What is off the shape gym's registry gives a plan and an agent's changes, as jsonpath. Each part speaks of @, and the
-- parts join into the predicates that speak of a whole column, $.
\set rest_off 'exists(@.restSeconds ? (@.type() != "number" || @ != @.floor() || @ < 15 || @ > 900))'
\set target_off '@.type() != "object" || exists(@.keyvalue() ? (@.key != "reps" && @.key != "weightKg")) || exists(@.reps ? (@.type() != "number" || @ != @.floor() || @ < 1 || @ > 100)) || exists(@.weightKg ? (@.type() != "number" || @ * 100 != (@ * 100).floor()))'
\set targets_off '(@.sets.type() != "array" || @.sets.size() > 20 || exists(@.sets[*] ? (' :target_off ')))'
\set movement_off '(!exists(@.exerciseId) || @.exerciseId.type() != "string" || !(@.exerciseId like_regex "^[A-Za-z0-9_-]{1,64}$"))'
\set line_off '@.type() != "object" || exists(@.keyvalue() ? (@.key != "exerciseId" && @.key != "restSeconds" && @.key != "sets")) || ' :movement_off ' || ' :rest_off ' || ' :targets_off
\set side_off '@.type() != "object" || exists(@.keyvalue() ? (@.key != "restSeconds" && @.key != "sets")) || ' :rest_off ' || ' :targets_off
\set change_off '@.type() != "object" || exists(@.keyvalue() ? (@.key != "kind" && @.key != "exerciseId" && @.key != "before" && @.key != "after")) || !exists(@.kind ? (@ == "kept" || @ == "added" || @ == "removed" || @ == "retargeted")) || ' :movement_off ' || exists(@.before ? (' :side_off ')) || exists(@.after ? (' :side_off '))'
\set picture_off '@.type() != "object" || exists(@.keyvalue() ? (@.key != "id" && @.key != "mediaType" && @.key != "localOnly")) || !exists(@.id ? (@ like_regex "^[A-Za-z0-9_-]{8,64}$")) || !exists(@.mediaType ? (@ like_regex "^.{1,255}$")) || exists(@.localOnly ? (@.type() != "boolean"))'

\set scheme_off '$.type() != "array" || $.size() > 20 || exists($[*] ? (' :target_off '))'
\set plan_off '$.type() != "object" || exists($.keyvalue() ? (@.key != "routine" && @.key != "entries")) || !exists($.routine) || $.routine.type() != "string" || !exists($.entries) || $.entries.type() != "array" || $.entries.size() > 50 || exists($.entries[*] ? (' :line_off '))'
\set changes_off '$.type() != "array" || $.size() > 100 || exists($[*] ? (' :change_off '))'
\set pictures_off '$.type() != "array" || $.size() > 1 || exists($[*] ? (' :picture_off '))'

-- The records the copy would carry, and each rule of the import they break (packages/sync/crates/postgres/src/import).
-- A rule a table's own check already holds is not asked again, and the rules SQL cannot state wait for the rehearsal.
with kind (position, name, words) as (values
  (1, 'routine', 'routines'),
  (2, 'routineCreation', 'routines as they were first created'),
  (3, 'exercise', 'movements people made'),
  (4, 'exerciseName', 'names people gave seed movements'),
  (5, 'session', 'workouts'),
  (6, 'set', 'sets'),
  (7, 'note', 'notes for Coach'),
  (8, 'weighin', 'weigh-ins'),
  (9, 'prefs', 'gym settings'),
  (10, 'proposal', 'proposed routine changes'),
  (11, 'workoutProposal', 'proposed workout changes'),
  (12, 'thread', 'Coach conversations'),
  (13, 'message', 'Coach messages'),
  (14, 'page', 'journal pages'),
  (15, 'journalState', 'journal first-run states'),
  (16, 'revision', 'overwritten journal texts'),
  (17, 'deleted', 'ids of deleted records'),
  (18, 'head', 'accounts'' heads, one for each product')
),
head as (
  select key, owner, split_part(key, '/', 2) as product, seq, counters, state, open
  from sync_scopes
  where kind = 'product' and split_part(key, '/', 2) in ('gym', 'journal')
),
record (kind, type, product, owner, id, id_fits, seq, rc, ru, has_life, stamps) as not materialized (
  select 'routine', 'routine', 'gym', user_id, id, id ~ :'minted_id', seq, rc, ru, num_nulls(born, life_stamp) = 0,
    array[born, life_stamp, name_stamp, position_stamp, entries_stamp, created_door_stamp, revision_stamp, created_entries_stamp]
  from gym_routines
  union all
  select 'routineCreation', 'routineCreation', 'gym', user_id, routine_id, routine_id ~ :'minted_id', seq, rc, ru, true,
    array[snapshot_stamp]
  from gym_routine_creations
  union all
  select 'exercise', 'exercise', 'gym', created_by, id, id ~ :'movement_id', seq, rc, ru, num_nulls(born, life_stamp) = 0,
    array[born, life_stamp, name_stamp, pattern_stamp, equipment_stamp, step_kg_stamp, aliases_stamp]
  from gym_exercises where created_by is not null
  union all
  select 'exerciseName', 'exerciseName', 'gym', user_id, exercise_id, exercise_id ~ :'movement_id', seq, rc, ru, true,
    array[name_stamp, equipment_stamp, load_count_stamp, aliases_stamp]
  from gym_exercise_names
  union all
  select 'session', 'session', 'gym', user_id, id, id ~ :'minted_id', seq, rc, ru, num_nulls(born, life_stamp) = 0,
    array[born, life_stamp, routine_id_stamp, history_routine_id_stamp, plan_stamp, plan_revision_stamp, routine_revision_stamp,
      started_at_stamp, finished_at_stamp, closed_by_stamp, display_name_stamp]
  from gym_sessions
  union all
  select 'set', 'set', 'gym', user_id, id, id ~ :'minted_id', seq, rc, ru, num_nulls(born, life_stamp) = 0,
    array[born, life_stamp, session_id_stamp, exercise_id_stamp, weight_kg_stamp, reps_stamp, note_stamp, completed_at_stamp]
  from gym_sets
  union all
  select 'note', 'note', 'gym', user_id, id, id ~ :'minted_id', seq, rc, ru, num_nulls(born, life_stamp) = 0,
    array[born, life_stamp, title_stamp, body_stamp, ord_stamp, updated_at_stamp]
  from gym_notes
  union all
  select 'weighin', 'weighin', 'gym', user_id, to_char(date_local, 'YYYY-MM-DD'), to_char(date_local, 'YYYY-MM-DD') ~ :'day_id', seq, rc, ru,
    life_stamp is not null, array[life_stamp, kg_stamp, recorded_at_stamp]
  from gym_bodyweight
  union all
  select 'prefs', 'prefs', 'gym', user_id, 'prefs', true, seq, rc, ru, true,
    array[units_stamp, rest_seconds_stamp, rest_sound_stamp, confirm_haptic_stamp, confirm_sound_stamp]
  from gym_preferences
  union all
  select 'proposal', 'proposal', 'gym', user_id, id, id ~ :'minted_id', seq, rc, ru, num_nulls(born, life_stamp) = 0,
    array[born, life_stamp, routine_id_stamp, intent_stamp, proposed_name_stamp, summary_stamp, changes_stamp, door_stamp,
      connection_stamp, agent_stamp, thread_id_stamp, state_stamp, superseded_by_stamp, settled_at_stamp, base_revision_stamp,
      base_name_stamp, change_count_stamp]
  from gym_proposals
  union all
  select 'workoutProposal', 'workoutProposal', 'gym', user_id, id, id ~ :'minted_id', seq, rc, ru, num_nulls(born, life_stamp) = 0,
    array[born, life_stamp, session_id_stamp, base_revision_stamp, change_count_stamp, summary_stamp, changes_stamp, door_stamp,
      connection_stamp, agent_stamp, thread_id_stamp, state_stamp, superseded_by_stamp, settled_at_stamp]
  from gym_workout_proposals
  union all
  select 'thread', 'thread', 'gym', user_id, id, id ~ :'minted_id', seq, rc, ru, num_nulls(born, life_stamp) = 0,
    array[born, life_stamp, title_stamp]
  from gym_threads
  union all
  select 'message', 'message', 'gym', user_id, id, id ~ :'minted_id', seq, rc, ru, num_nulls(born, life_stamp) = 0,
    array[born, life_stamp, thread_id_stamp, role_stamp, replica_stamp, text_stamp, state_stamp, truncated_stamp, receipt_stamp,
      calls_stamp, pictures_stamp, at_stamp]
  from gym_messages
  union all
  select 'page', 'page', 'journal', user_id, day::text, to_char(day, 'YYYY-MM-DD') ~ :'day_id', seq, rc, ru, true,
    array[mood_stamp, energy_stamp, source_stamp, document_stamp_stamp]
  from journal_page
  union all
  select 'journalState', 'journalState', 'journal', user_id, 'journalState', true, seq, rc, ru, true,
    array[placeholder_stamp, privacy_line_stamp, first_page_stamp, scales_stamp]
  from journal_sync_state
  union all
  select 'revision', 'revision', 'journal', user_id, ctid::text, true, engine_rev, null, (extract(epoch from superseded_at) * 1000)::bigint,
    true, '{}'
  from journal_page_revision
  union all
  select 'deleted', spent.type, head.product, head.owner, spent.id,
    spent.id ~ case spent.type when 'exercise' then :'movement_id' when 'weighin' then :'day_id' else :'minted_id' end,
    spent.seq, null, null, true, array[spent.born, spent.life_stamp]
  from sync_spent spent join head on head.key = spent.scope_key
),
-- What a record breaks whatever its kind.
broken_by_any (kind, owner, id, rule) as (
  select record.kind, record.owner, record.id, asked.rule
  from record
  left join head on head.owner = record.owner and head.product = record.product
  cross join lateral (
    select bool_or(stamp = '0:0:') as is_unset,
      bool_or(stamp !~ '^(0|[1-9][0-9]*):(0|[1-9][0-9]*):[ -~]*$' or length(stamp) > 92) as is_unreadable,
      max(case when ms ~ '^[0-9]+$' and length(ms) <= 16 then ms::bigint end) as latest_ms
    from unnest(record.stamps) as held (stamp) cross join lateral split_part(stamp, ':', 1) as ms
  ) as stamped
  cross join lateral (values
    (record.seq is null, 'never numbered by the sync engine, so the copy would leave it behind'),
    (not record.id_fits, 'an id its type does not take'),
    (record.seq < 1 or record.seq > coalesce(head.seq, 0), 'a number outside its account''s order'),
    (record.seq is not null and not record.has_life, 'no stamp of its birth or of its life'),
    (greatest(record.rc, record.ru, stamped.latest_ms) > :latest_ms, 'a time ahead of the clock'),
    (stamped.is_unset, 'an unset stamp'),
    (stamped.is_unreadable, 'a stamp that does not read as one')
  ) as asked (is_broken, rule)
  where asked.is_broken
  union
  select record.kind, record.owner, record.id, 'an id that is also among the deleted ones'
  from record
  join sync_spent spent using (type, id)
  cross join lateral (select spent.scope_key = 'acct:' || record.owner || '/' || record.product as is_own) as held
  where case when record.kind = 'deleted' then record.type <> 'weighin' and not is_own when record.type = 'weighin' then is_own else true end
),
-- What a record of one kind breaks: a field that is set, as its stamp says, holds what gym's registry or journal's takes.
broken_by_kind (kind, owner, id, rule) as (
  select 'routine', user_id, id, rule
  from gym_routines routine
  cross join lateral (values
    (name_stamp, octet_length(name) between 1 and 240, 'a name that is empty or past 240 bytes'),
    (position_stamp, position >= 0, 'a position below 0'),
    (revision_stamp, revision >= 1, 'a revision below 1'),
    (created_entries_stamp, created_entries >= 0, 'no count of its first lines, or one below 0'),
    (created_door_stamp, created_door is not null, 'no door it was created through'),
    (entries_stamp, (select count(*) <= 50 from gym_routine_entries line where line.routine_id = routine.id), 'more than 50 lines'),
    (entries_stamp, not exists (
      select from gym_routine_entries line
      where line.routine_id = routine.id
        and (line.exercise_id !~ :'movement_id' or (line.rest_seconds_present and line.rest_seconds is null))
    ) and not exists (
      select from gym_routine_entry_sets target
      where target.routine_id = routine.id
        and ((target.reps_present and target.reps is null) or (target.weight_kg_present and target.weight_kg is null))
    ), 'a line that is off its shape')
  ) as field (stamp, fits, rule)
  where stamp is not null and fits is not true
  union all
  select 'routineCreation', user_id, routine_id, 'a snapshot that may be past the 1,048,576 bytes of a record'
  from gym_routine_creations
  where octet_length(routine::text) > 1048576
  union all
  select 'exercise', created_by, id, rule
  from gym_exercises movement
  cross join lateral (values
    (name_stamp, octet_length(name) between 1 and 240, 'a name that is empty or past 240 bytes'),
    (step_kg_stamp, step_kg between 0.01 and 99.99, 'a step outside 0.01 to 99.99 kg'),
    (aliases_stamp, not exists (
      select from gym_exercise_aliases alias
      where alias.user_id = movement.created_by and alias.exercise_id = movement.id
      having sum(case jsonb_typeof(sync_positions) when 'array' then jsonb_array_length(sync_positions) else 1 end) > 5
        or bool_or(octet_length(alias.name) not between 1 and 240)
    ), 'more than 5 former names, or one that is empty or past 240 bytes')
  ) as field (stamp, fits, rule)
  where created_by is not null and stamp is not null and fits is not true
  union all
  select 'exerciseName', user_id, exercise_id, rule
  from gym_exercise_names named
  cross join lateral (values
    (name_stamp, octet_length(name) between 1 and 240, 'a name that is absent, empty or past 240 bytes'),
    (equipment_stamp, equipment is not null, 'no equipment where it sets one'),
    (load_count_stamp, load_count is not null, 'no load count where it sets one'),
    (aliases_stamp, not exists (
      select from gym_exercise_aliases alias
      where alias.user_id = named.user_id and alias.exercise_id = named.exercise_id
      having sum(case jsonb_typeof(sync_positions) when 'array' then jsonb_array_length(sync_positions) else 1 end) > 5
        or bool_or(octet_length(alias.name) not between 1 and 240)
    ), 'more than 5 former names, or one that is empty or past 240 bytes')
  ) as field (stamp, fits, rule)
  where stamp is not null and fits is not true
  union all
  select 'session', user_id, id, rule
  from gym_sessions
  cross join lateral (values
    (routine_id_stamp, routine_id is null or routine_id ~ :'minted_id', 'a routine whose id is off its pattern'),
    (history_routine_id_stamp, history_routine_id is null or history_routine_id ~ :'minted_id', 'a past routine whose id is off its pattern'),
    (plan_stamp, plan is null or (octet_length(plan ->> 'routine') <= 240 and not plan @@ :'plan_off'), 'a plan that is off its shape'),
    (plan_revision_stamp, plan_revision >= 1, 'no plan revision where it sets one, or one below 1'),
    (routine_revision_stamp, routine_revision >= 1, 'no routine revision where it sets one, or one below 1'),
    (started_at_stamp, started_at >= 'epoch', 'a start before 1970'),
    (finished_at_stamp, finished_at >= 'epoch', 'no finish where it sets one, or one before 1970'),
    (closed_by_stamp, closed_by is not null, 'no word on how it was closed where it sets one'),
    (display_name_stamp, display_name is null or octet_length(display_name) <= 240, 'a name past 240 bytes')
  ) as field (stamp, fits, rule)
  where stamp is not null and fits is not true
  union all
  select 'set', user_id, id, 'a workout that is absent from the account'
  from gym_sets logged
  where life_stamp is not null and (session_id_stamp is null or not exists (
    select from gym_sessions workout
    where workout.id = logged.session_id and workout.user_id = logged.user_id and workout.seq is not null
  ))
  union all
  select 'set', user_id, id, rule
  from gym_sets
  cross join lateral (values
    (exercise_id_stamp, exercise_id ~ :'movement_id', 'a movement whose id is off its pattern'),
    (note_stamp, octet_length(note) <= 4000, 'a note past 4,000 bytes'),
    (completed_at_stamp, completed_at >= 'epoch', 'a time before 1970')
  ) as field (stamp, fits, rule)
  where stamp is not null and fits is not true
  union all
  select 'note', user_id, id, rule
  from gym_notes
  cross join lateral (
    select case when ord ~ '^[a-z]' then ascii(ord) - ascii('a') + 2 when ord ~ '^[A-Z]' then ascii('Z') - ascii(ord) + 2 end as digits
  ) as whole
  cross join lateral (values
    (ord_stamp, ord ~ '^[0-9A-Za-z]+$' and ord <> 'A' || repeat('0', 26) and length(ord) >= whole.digits
      and (length(ord) = whole.digits or ord !~ '0$'), 'a place in the list that is not an order key'),
    (updated_at_stamp, updated_at >= 'epoch', 'a time before 1970')
  ) as field (stamp, fits, rule)
  where stamp is not null and fits is not true
  union all
  select 'weighin', user_id, to_char(date_local, 'YYYY-MM-DD'), rule
  from gym_bodyweight
  cross join lateral (values
    (recorded_at_stamp, recorded_at >= 0, 'a time before 1970'),
    (life_stamp, kg_stamp = life_stamp and recorded_at_stamp = life_stamp, 'parts written at different stamps')
  ) as field (stamp, fits, rule)
  where stamp is not null and fits is not true
  union all
  select 'proposal', user_id, id, rule
  from gym_proposals proposal
  cross join lateral (values
    (routine_id_stamp, routine_id ~ :'minted_id', 'a routine whose id is off its pattern'),
    (base_revision_stamp, base_revision >= 1, 'a base revision below 1'),
    (base_name_stamp, octet_length(base_name) <= 240, 'a base name past 240 bytes'),
    (change_count_stamp, changes >= 0, 'a count of changes below 0'),
    (proposed_name_stamp, octet_length(proposed_name) <= 240, 'a proposed name past 240 bytes'),
    (summary_stamp, octet_length(summary) <= 400, 'a summary past 400 bytes'),
    (changes_stamp, (select count(*) <= 100 from gym_proposal_changes change where change.proposal_id = proposal.id), 'more than 100 changes'),
    (changes_stamp, not exists (
      select from gym_proposal_changes change
      where change.proposal_id = proposal.id and (
        change.exercise_id !~ :'movement_id'
        or (before_present and before_sets_present and (before_sets @@ :'scheme_off') is not false)
        or (before_present and before_rest_present and (before_rest_seconds between 15 and 900) is not true)
        or (after_present and after_sets_present and (after_sets @@ :'scheme_off') is not false)
        or (after_present and after_rest_present and (after_rest_seconds between 15 and 900) is not true)
      )
    ), 'a change that is off its shape'),
    (connection_stamp, octet_length(connection) <= 128, 'a connection past 128 bytes'),
    (agent_stamp, char_length(agent) <= 64, 'an agent''s name past 64 characters'),
    (thread_id_stamp, thread_id is null or thread_id ~ :'minted_id', 'a conversation whose id is off its pattern'),
    (superseded_by_stamp, superseded_by ~ :'minted_id', 'a successor that is absent or whose id is off its pattern'),
    (settled_at_stamp, settled_at >= 'epoch', 'no time it was settled where it sets one, or one before 1970')
  ) as field (stamp, fits, rule)
  where stamp is not null and fits is not true
  union all
  select 'workoutProposal', user_id, id, rule
  from gym_workout_proposals
  cross join lateral (values
    (session_id_stamp, session_id ~ :'minted_id', 'a workout that is absent or whose id is off its pattern'),
    (base_revision_stamp, base_revision >= 1, 'no base revision, or one below 1'),
    (change_count_stamp, change_count >= 0, 'no count of changes, or one below 0'),
    (summary_stamp, octet_length(summary) <= 400, 'a summary that is absent or past 400 bytes'),
    (changes_stamp, not changes @@ :'changes_off', 'changes that are off their shape'),
    (door_stamp, door is not null, 'no door'),
    (connection_stamp, octet_length(connection) <= 128, 'a connection that is absent or past 128 bytes'),
    (agent_stamp, char_length(agent) <= 64, 'an agent''s name that is absent or past 64 characters'),
    (thread_id_stamp, thread_id is null or thread_id ~ :'minted_id', 'a conversation whose id is off its pattern'),
    (state_stamp, state is not null, 'no state'),
    (superseded_by_stamp, superseded_by ~ :'minted_id', 'a successor that is absent or whose id is off its pattern'),
    (settled_at_stamp, settled_at >= 'epoch', 'no time it was settled where it sets one, or one before 1970')
  ) as field (stamp, fits, rule)
  where stamp is not null and fits is not true
  union all
  select 'thread', user_id, id, 'a title that is absent, empty or past 8,000 bytes'
  from gym_threads
  where title_stamp is not null and (octet_length(title) between 1 and 8000) is not true
  union all
  select 'message', said.user_id, said.id, rule
  from gym_messages said
  cross join lateral (values
    (said.life_stamp, said.thread_id_stamp is not null and exists (
      select from gym_threads thread
      where thread.id = said.thread_id and thread.user_id = said.user_id and thread.seq is not null
    ), 'a conversation that is absent from the account'),
    (role_stamp, role in ('lifter', 'coach'), 'a role that is neither the lifter''s nor Coach''s'),
    (replica_stamp, replica ~ '^rp_[0-9a-f]{32}$', 'a device whose id is absent or off its pattern'),
    (text_stamp, octet_length(body) <= 131072, 'a text that is absent or past 131,072 bytes'),
    (state_stamp, state in ('running', 'interrupted', 'completed', 'declined', 'failed', 'stopped'), 'a state it does not know'),
    (truncated_stamp, truncated is not null, 'no word on whether it was cut short where it sets one'),
    (receipt_stamp, octet_length(receipt::text) <= 16384, 'a receipt that is absent or may be past 16,384 bytes'),
    (calls_stamp, octet_length(calls::text) <= 32768, 'calls that are absent or may be past 32,768 bytes'),
    (pictures_stamp, not pictures @@ :'pictures_off', 'pictures that are off their shape'),
    (at_stamp, at >= 0, 'a time that is absent or before 1970')
  ) as field (stamp, fits, rule)
  where stamp is not null and fits is not true
  union all
  select 'page', user_id, day::text, rule
  from journal_page
  cross join lateral (values
    ('always held', octet_length(body) <= 131072, 'a text past 131,072 bytes'),
    (body_rev::text, body_rev between 1 and seq, 'a text numbered outside the page''s order'),
    (document_stamp_stamp, stamp_ms between 0 and 9007199254740991 and stamp_counter between 0 and 4294967295
      and octet_length(stamp_actor) <= 64, 'a writing stamp outside its bounds')
  ) as field (stamp, fits, rule)
  where stamp is not null and fits is not true
  union all
  select 'journalState', user_id, 'journalState', 'a state that is neither pending nor retired'
  from journal_sync_state
  where (placeholder_stamp is not null and placeholder not in ('pending', 'retired'))
    or (privacy_line_stamp is not null and privacy_line not in ('pending', 'retired'))
    or (first_page_stamp is not null and first_page not in ('pending', 'retired'))
    or (scales_stamp is not null and scales not in ('pending', 'retired'))
  union all
  select 'revision', user_id, ctid::text, 'a text past 131,072 bytes'
  from journal_page_revision
  where octet_length(body) > 131072
  union all
  select 'revision', revision.user_id, revision.ctid::text, rule
  from journal_page_revision revision left join journal_page page using (user_id, day)
  cross join lateral (values
    (page.day is null, 'a day with no page, which the copy adds blank'),
    (revision.engine_rev >= coalesce(page.body_rev, page.seq), 'a number that does not come before its page''s text')
  ) as asked (is_broken, rule)
  where is_broken
  union all
  select 'head', owner, product, rule
  from head
  cross join lateral (values
    ('{"note": 0}' || counters = jsonb_build_object('note', (
      select count(*) from gym_notes where user_id = owner and product = 'gym' and seq is not null
    )), 'a count of notes other than the notes it holds'),
    ((select octet_length(name) <= 320 from users where id = owner), 'an owner whose name is past 320 bytes'),
    (state = 'alive', 'a mark that it is dead'),
    (not open, 'a mark that it is open, which only a roadmap''s tree may be')
  ) as field (fits, rule)
  where fits is not true
),
broken as (
  select * from broken_by_any
  union all
  select * from broken_by_kind
),
person as (
  select owner,
    bool_or(product = 'gym') as holds_gym,
    max(ru) filter (where product = 'gym' and ru <= :latest_ms) as gym_ms,
    max(ru) filter (where kind = 'page' and ru <= :latest_ms) as page_ms
  from record
  where kind <> 'deleted'
  group by owner
),
-- Whoever has a page with a character that is not whitespace, as the C++ server tells a written page (PgSyncStore).
writer as (
  select distinct user_id as owner
  from journal_page
  where body ~ '[^\u0009-\u000D\u0020\u00A0\u1680\u2000-\u200A\u2028-\u2029\u202F\u205F\u3000\uFEFF]'
),
answer (heading, position, line) as (
  -- Gym's 90 days would count its adoption of 2026-10-04, which stamped every row it found.
  select 'people', position, format('%9s  %s', number, words)
  from (
    select count(*) filter (where holds_gym) as gym,
      count(*) filter (where gym_ms > :days_7_ago) as gym_7,
      count(*) filter (where gym_ms > :days_30_ago) as gym_30,
      count(writer.owner) as written,
      count(*) filter (where page_ms > :days_7_ago) as journal_7,
      count(*) filter (where page_ms > :days_30_ago) as journal_30,
      count(*) filter (where page_ms > :days_90_ago) as journal_90,
      count(*) filter (where greatest(gym_ms, page_ms) > :days_30_ago) as either_30
    from person left join writer using (owner)
  ) as counted
  cross join lateral (values
    (1, gym, 'accounts hold gym records'),
    (2, gym_7, 'accounts changed a gym record in the last 7 days'),
    (3, gym_30, 'accounts changed a gym record in the last 30 days'),
    (4, written, 'accounts hold written journal pages'),
    (5, journal_7, 'accounts changed a page in the last 7 days'),
    (6, journal_30, 'accounts changed a page in the last 30 days'),
    (7, journal_90, 'accounts changed a page in the last 90 days'),
    (8, either_30, 'accounts changed either in the last 30 days')
  ) as told (position, number, words)
  union all
  select 'hours', hour, format('%9s  %s:00 to %s:59 UTC', count(distinct changed_at::date), to_char(hour, 'FM00'), to_char(hour, 'FM00'))
  from generate_series(0, 23) as hour
  left join (
    select to_timestamp(ru / 1000.0) at time zone 'UTC' as changed_at
    from record
    where ru > :days_28_ago and ru <= :latest_ms
  ) as change on extract(hour from changed_at) = hour
  group by hour
  union all
  select 'kinds', kind.position, format('%9s %9s  %s', coalesce(held.records, 0), coalesce(refused.records, 0), kind.words)
  from kind
  left join (
    select kind as name, count(*) as records from record group by kind
    union all
    select 'head', count(*) from head
  ) as held using (name)
  left join (
    select kind as name, count(distinct (owner, id)) as records from broken group by kind
  ) as refused using (name)
  union all
  select 'rules', row_number() over (order by kind.position, rule collate "C"), format('%9s  %s: %s', count(*), kind.words, rule)
  from broken join kind on kind.name = broken.kind
  group by kind.position, kind.words, rule
)
select string_agg(line, e'\n' order by position) filter (where heading = 'people') as people,
  string_agg(line, e'\n' order by position) filter (where heading = 'hours') as hours,
  string_agg(line, e'\n' order by position) filter (where heading = 'kinds') as kinds,
  coalesce(string_agg(line, e'\n' order by position) filter (where heading = 'rules'), '     none') as rules
from answer \gset

\echo 'WHAT GYM AND JOURNAL HOLD IN PRODUCTION'
\echo
\echo 'Whom does the switch meet, and does "no way back" still read right?'
\echo 'Decides gym-service.md 15.2 (R-10) and journal-service.md 15 (R-11). The owner''s own accounts are among these.'
\echo :people
\echo
\echo 'When is it quiet? On how many of the last 28 days someone changed a gym record or a page in each hour.'
\echo 'Decides the hour of the window, gym-service.md 15.1. A record changed again counts at its last change alone, and a deletion does not count.'
\echo :hours
\echo
\echo 'What does the copy carry, and how much of it would the import refuse?'
\echo 'Decides how long the window is, gym-service.md 15.1, and what an admission mends before the copy, section 9 of both.'
\echo '  records   refused'
\echo :kinds
\echo
\echo 'Which rules do the refused ones break? A record can break several.'
\echo 'Decides what the admissions mend, gym-service.md 9.'
\echo :rules

\echo
\echo 'How many receipts does the copy carry, and how many keep an old hash because they kept no request?'
\echo 'Decides how long the window is, gym-service.md 15.1, and what the copy marks, section 6.4.'
select format('%9s  %s', number, words)
from (
  select count(*) filter (where kind = 'set') as sets,
    count(*) filter (where sync_kind = 'starts') as starts,
    count(*) filter (where sync_kind = 'imports') as imports,
    count(*) filter (where sync_kind = 'imports' and sync_args is null) as imports_bare,
    count(*) filter (where kind = 'session' and sync_kind is null) as unnamed
  from gym_write_receipts
) as written
cross join (select count(*) as corrections, count(*) filter (where sync_args is null) as corrections_bare from gym_correction_receipts) as corrected
cross join (select count(*) as proposals from gym_proposal_applies) as applied
cross join (select count(*) as workout_proposals from gym_workout_proposal_applies) as workout_applied
cross join (select count(*) as notes from gym_note_saves) as saved
cross join (select count(*) as movements from gym_exercise_updates) as updated
cross join lateral (values
  (1, sets, 'sets'),
  (2, starts, 'workout starts'),
  (3, imports, 'workout imports'),
  (4, imports_bare, 'of those imports kept no request'),
  (5, unnamed, 'workout starts or imports from before the engine, which do not say which and kept no request'),
  (6, corrections, 'workout corrections'),
  (7, corrections_bare, 'of those corrections kept no request'),
  (8, proposals, 'routine changes applied'),
  (9, workout_proposals, 'workout changes applied'),
  (10, notes, 'notes saved by Coach'),
  (11, movements, 'movements updated by an agent')
) as told (position, number, words)
order by position;

\echo
\echo 'Do journal texts pass the limit of 131,072 bytes?'
\echo 'Decides whether the import learns to take a longer text, journal-service.md 9 (L-3).'
select format('%9s  %s', number, words)
from (
  select count(*) filter (where octet_length(body) > 131072) as pages, count(*) filter (where octet_length(body) > 1048576) as pages_past_record
  from journal_page
) as page
cross join (
  select count(*) filter (where octet_length(body) > 131072) as revisions from journal_page_revision
) as revision
cross join lateral (values
  (1, pages, 'pages'),
  (2, pages_past_record, 'of those pages also pass 1,048,576 bytes, more than any record may take, so L-3 alone does not carry them'),
  (3, revisions, 'overwritten texts')
) as told (position, number, words)
order by position;

\echo
\echo 'How many blank pages does the copy add?'
\echo 'Decides journal-service.md 9: an overwritten text needs its day''s page to stand under.'
select format('%9s  %s', number, words)
from (
  select count(distinct (user_id, day)) as pages, count(*) as revisions
  from journal_page_revision revision
  where not exists (select from journal_page page where page.user_id = revision.user_id and page.day = revision.day)
) as alone
cross join lateral (values
  (1, pages, 'blank pages'),
  (2, revisions, 'overwritten texts stand on those days')
) as told (position, number, words)
order by position;

\echo
\echo 'How many passages does Echoes hold in memory?'
\echo 'Decides journal-service.md 7.5: a page is judged against the account''s newest 20,000.'
select format('%9s  %s', number, words)
from (select count(*) as accounts from ai_consent where feature = 'echoes' and answer = 'on') as consent
cross join (
  select coalesce(max(passages), 0) as largest from (select count(*) as passages from journal_span group by user_id) as held
) as span
cross join lateral (values
  (1, accounts, 'accounts have Echoes on'),
  (2, largest, 'passages in the account that holds the most')
) as told (position, number, words)
order by position;

\echo
\echo 'Whose connections to /mcp end at the switch?'
\echo 'Decides who is told to connect again, gym-service.md 7: tokens in use that no grant stands behind.'
select format('%9s  %s', number, words)
from (
  select count(*) as tokens, count(distinct (token.user_id, token.client_id)) as connections, count(distinct token.user_id) as accounts
  from oauth_tokens token
  join users account on account.id = token.user_id and account.deleted_at is null and account.oauth_generation = token.account_generation
  -- /mcp also serves a token bound to its bare origin (audienceMatches in backend/platform/domain/OAuth.cpp).
  where token.resource ~ '^https?://[^/]+(/mcp)?$'
    and (token.expires_ms > :now_ms or (token.rotated_ms is null and token.refresh_expires_ms > :now_ms))
    and not exists (
      select from oauth_grants grant_held where grant_held.user_id = token.user_id and grant_held.client_id = token.client_id
    )
) as ungranted
cross join lateral (values
  (1, tokens, 'tokens'),
  (2, connections, 'connections, each an account and an app'),
  (3, accounts, 'accounts')
) as told (position, number, words)
order by position;

\echo
\echo 'Are the seed movements the ones the service will compile in?'
\echo 'Decides whether production is mended before the copy, gym-service.md 5.3.'
with seed (id, name, pattern, equipment, step_kg, load_count) as (values
  ('back-squat', 'Back Squat', 'squat', 'barbell', 2.5, null),
  ('front-squat', 'Front Squat', 'squat', 'barbell', 2.5, null),
  ('goblet-squat', 'Goblet Squat', 'squat', 'dumbbell', 2.0, 1),
  ('bulgarian-split-squat', 'Bulgarian Split Squat', 'squat', 'dumbbell', 2.0, null),
  ('walking-lunge', 'Walking Lunge', 'squat', 'dumbbell', 2.0, null),
  ('step-up', 'Step Up', 'squat', 'dumbbell', 2.0, null),
  ('leg-press', 'Leg Press', 'squat', 'machine', 5.0, null),
  ('hack-squat', 'Hack Squat', 'squat', 'machine', 5.0, null),
  ('deadlift', 'Deadlift', 'hinge', 'barbell', 2.5, null),
  ('sumo-deadlift', 'Sumo Deadlift', 'hinge', 'barbell', 2.5, null),
  ('romanian-deadlift', 'Romanian Deadlift', 'hinge', 'barbell', 2.5, null),
  ('trap-bar-deadlift', 'Trap Bar Deadlift', 'hinge', 'barbell', 2.5, null),
  ('good-morning', 'Good Morning', 'hinge', 'barbell', 2.5, null),
  ('hip-thrust', 'Hip Thrust', 'hinge', 'barbell', 2.5, null),
  ('back-extension', 'Back Extension', 'hinge', 'bodyweight', 2.5, null),
  ('kettlebell-swing', 'Kettlebell Swing', 'hinge', 'kettlebell', 4.0, null),
  ('bench-press', 'Bench Press', 'press', 'barbell', 2.5, null),
  ('incline-bench-press', 'Incline Bench Press', 'press', 'barbell', 2.5, null),
  ('close-grip-bench-press', 'Close Grip Bench Press', 'press', 'barbell', 2.5, null),
  ('overhead-press', 'Overhead Press', 'press', 'barbell', 2.5, null),
  ('push-press', 'Push Press', 'press', 'barbell', 2.5, null),
  ('dumbbell-bench-press', 'Dumbbell Bench Press', 'press', 'dumbbell', 2.0, null),
  ('incline-dumbbell-press', 'Incline Dumbbell Press', 'press', 'dumbbell', 2.0, null),
  ('dumbbell-shoulder-press', 'Dumbbell Shoulder Press', 'press', 'dumbbell', 2.0, null),
  ('machine-chest-press', 'Machine Chest Press', 'press', 'machine', 5.0, null),
  ('machine-shoulder-press', 'Machine Shoulder Press', 'press', 'machine', 5.0, null),
  ('dip', 'Dip', 'press', 'bodyweight', 2.5, null),
  ('push-up', 'Push Up', 'press', 'bodyweight', 2.5, null),
  ('pull-up', 'Pull Up', 'pull', 'bodyweight', 2.5, null),
  ('chin-up', 'Chin Up', 'pull', 'bodyweight', 2.5, null),
  ('muscle-up', 'Muscle Up', 'pull', 'bodyweight', 2.5, null),
  ('lat-pulldown', 'Lat Pulldown', 'pull', 'cable', 2.5, null),
  ('barbell-row', 'Barbell Row', 'pull', 'barbell', 2.5, null),
  ('dumbbell-row', 'Dumbbell Row', 'pull', 'dumbbell', 2.0, 1),
  ('chest-supported-row', 'Chest Supported Row', 'pull', 'machine', 5.0, null),
  ('seated-cable-row', 'Seated Cable Row', 'pull', 'cable', 2.5, null),
  ('face-pull', 'Face Pull', 'pull', 'cable', 2.5, null),
  ('barbell-shrug', 'Barbell Shrug', 'pull', 'barbell', 2.5, null),
  ('inverted-row', 'Inverted Row', 'pull', 'bodyweight', 2.5, null),
  ('farmers-carry', 'Farmers Carry', 'carry', 'dumbbell', 2.0, null),
  ('suitcase-carry', 'Suitcase Carry', 'carry', 'dumbbell', 2.0, 1),
  ('overhead-carry', 'Overhead Carry', 'carry', 'dumbbell', 2.0, null),
  ('plank', 'Plank', 'core', 'bodyweight', 2.5, null),
  ('hanging-leg-raise', 'Hanging Leg Raise', 'core', 'bodyweight', 2.5, null),
  ('ab-wheel-rollout', 'Ab Wheel Rollout', 'core', 'bodyweight', 2.5, null),
  ('cable-crunch', 'Cable Crunch', 'core', 'cable', 2.5, null),
  ('pallof-press', 'Pallof Press', 'core', 'cable', 2.5, null),
  ('weighted-sit-up', 'Weighted Sit Up', 'core', 'bodyweight', 2.5, null),
  ('barbell-curl', 'Barbell Curl', 'isolation', 'barbell', 2.5, null),
  ('dumbbell-curl', 'Dumbbell Curl', 'isolation', 'dumbbell', 2.0, null),
  ('hammer-curl', 'Hammer Curl', 'isolation', 'dumbbell', 2.0, null),
  ('triceps-pushdown', 'Triceps Pushdown', 'isolation', 'cable', 2.5, null),
  ('skull-crusher', 'Skull Crusher', 'isolation', 'barbell', 2.5, null),
  ('overhead-triceps-extension', 'Overhead Triceps Extension', 'isolation', 'dumbbell', 2.0, 1),
  ('lateral-raise', 'Lateral Raise', 'isolation', 'dumbbell', 2.0, null),
  ('rear-delt-fly', 'Rear Delt Fly', 'isolation', 'dumbbell', 2.0, null),
  ('dumbbell-fly', 'Dumbbell Fly', 'isolation', 'dumbbell', 2.0, null),
  ('cable-fly', 'Cable Fly', 'isolation', 'cable', 2.5, null),
  ('leg-extension', 'Leg Extension', 'isolation', 'machine', 5.0, null),
  ('lying-leg-curl', 'Lying Leg Curl', 'isolation', 'machine', 5.0, null),
  ('standing-calf-raise', 'Standing Calf Raise', 'isolation', 'machine', 5.0, null),
  ('seated-calf-raise', 'Seated Calf Raise', 'isolation', 'machine', 5.0, null),
  ('wrist-curl', 'Wrist Curl', 'isolation', 'barbell', 2.5, null),
  ('hip-abduction', 'Hip Abduction', 'isolation', 'machine', 5.0, null)
)
select format('%9s  %s', number, words)
from (
  select count(*) filter (where held.id is null) as missing,
    count(*) filter (where seed.id is null) as extra,
    count(*) filter (where (held.name, held.pattern, held.equipment, held.step_kg, held.load_count)
      is distinct from (seed.name, seed.pattern, seed.equipment, seed.step_kg, seed.load_count)
      and seed.id is not null and held.id is not null) as other
  from seed full join (select * from gym_exercises where created_by is null) as held using (id)
) as compared
cross join lateral (values
  (1, other, 'seeds have another name, pattern, equipment, step or load count'),
  (2, missing, 'seeds are missing'),
  (3, extra, 'seeds are not in the list')
) as told (position, number, words)
order by position;

\echo
\echo 'Which app builds still sync?'
\echo 'Decides how many people hear 426 at the switch, journal-service.md 15: everyone whose app is not yet the version 17 one.'
\echo 'By the server''s own record, the devices signed in and seen in the last 30 days, an iPhone at the build it last used:'
-- What iOS sends for an app that names no agent of its own, the build being the release's run number. A device can send
-- any text, so only this one's number is printed.
\set iphone_agent '^Windmill/([1-9][0-9]{0,7}) CFNetwork/[0-9.]+ Darwin/[0-9.]+$'
select coalesce(string_agg(line, e'\n' order by line collate "C"), '     none')
from (
  select format('%9s  %s (accounts: %s)', count(*), device, count(distinct user_id)) as line
  from sessions
  cross join lateral (
    select case
      when user_agent ~ :'iphone_agent' then 'iPhones on build ' || substring(user_agent from :'iphone_agent')
      when user_agent like 'Windmill/%' then 'iPhones on a build they do not name'
      when user_agent like 'okhttp/%' then 'Android phones'
      when user_agent like 'Mozilla/%' then 'browsers'
      else 'devices of another kind'
    end as device
  ) as told
  where revoked_ms is null and last_seen_ms > :days_30_ago
  group by device
) as seen;
\echo 'By the apps'' own word in their events, the version each signed-in phone last named in those days:'
with install as (
  select distinct on (session_key) user_id,
    props ->> 'platform' as platform,
    coalesce(props ->> 'version', props ->> 'app_version') as version,
    props ->> 'build' as build,
    props ->> 'environment' as environment
  from events
  where user_id is not null and session_key is not null and ts > now() - interval '30 days'
    and props ->> 'platform' in ('ios', 'android')
  order by session_key, ts desc, id desc
)
select coalesce(string_agg(line, e'\n' order by line collate "C"), '     none')
from (
  select format('%9s  %s (accounts: %s)', count(*), release, count(distinct user_id)) as line
  from install
  cross join lateral (
    select concat(
      case platform when 'ios' then 'iPhone' else 'Android' end,
      -- An app wrote these, so only what reads as a version and a build is printed.
      case when version ~ '^[0-9]{1,4}([.][0-9]{1,4}){0,3}$' and build ~ '^[0-9]{1,8}$' then format(' %s build %s', version, build)
        else ' of a build it does not name' end,
      case when environment is distinct from 'production' then ', not a released build' end) as release
  ) as told
  group by release
) as named;

rollback;

\echo
\echo 'How much memory do PostgreSQL (windmill-db-1) and the services take? Docker''s answer, asked before the census, ends it.'
\echo 'The second figure of each line is the limit, or the whole host''s memory where a service has none.'
\echo 'Decides journal-service.md 8.1 (R-6) and gym-service.md 15.3, once roadmap''s service has cut over.'
