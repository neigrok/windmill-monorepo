#!/usr/bin/env python3
import argparse
import datetime
import hashlib
import json
import os
from pathlib import Path
import subprocess
import tempfile
import textwrap
import unittest
from urllib.parse import urlsplit, urlunsplit
import uuid


ROOT = Path(__file__).resolve().parents[2]
SCHEMA = ROOT / "backend/db/schema.sql"
CENSUS = ROOT / ".github/ops/gym-journal-census.sql"
WORKFLOW = ROOT / ".github/workflows/ops-gym-journal-census.yml"

JOHN, JANE, SAM, KIM = (f"00000000-0000-4000-8000-00000000000{digit}" for digit in "1234")
STAMP = "1760000000000:0:r_aaaaaaaaaaaa"
LATER = "1760000000001:0:r_aaaaaaaaaaaa"
OLD = 1760000000000
FUTURE = 9000000000000

# An account's records that break nothing: John's stand for a person at work, Sam's are what BROKEN varies.
WHOLE = """
insert into users (id, email, name) values
  (:'john', 'john@example.test', 'John Doe'), (:'jane', 'jane@example.test', 'Jane Doe'),
  (:'sam', 'sam@example.test', 'Sam Doe'), (:'kim', 'kim@example.test', repeat('Kim Doe ', 41));
insert into sync_scopes (key, kind, owner, seq, counters) values
  ('acct:' || :'john' || '/gym', 'product', :'john', 100, '{"note": 1}'), ('acct:' || :'john' || '/journal', 'product', :'john', 100, '{}'),
  ('acct:' || :'jane' || '/gym', 'product', :'jane', 100, '{"note": 0}'), ('acct:' || :'jane' || '/journal', 'product', :'jane', 100, '{}'),
  ('acct:' || :'sam' || '/gym', 'product', :'sam', 100, '{"note": 9}'),
  ('acct:' || :'kim' || '/journal', 'product', :'kim', 100, '{}'), ('acct:' || :'kim' || '/roadmap', 'product', :'kim', 100, '{"tree": 1}');
update sync_scopes set open = true where key = 'acct:' || :'kim' || '/journal';
insert into sync_scopes (key, kind, owner, seq, state, dead_at) values ('acct:' || :'sam' || '/journal', 'product', :'sam', 100, 'dead', 1);

insert into gym_routines (id, user_id, name, position, revision, created_entries, created_door, seq, rc, ru, born, life_stamp,
    name_stamp, position_stamp, entries_stamp, created_door_stamp, revision_stamp, created_entries_stamp) values
  ('routine_john', :'john', 'Big task', 0, 1, 1, 'mcp', 1, :old, :old, :'s', :'s', :'s', :'s', :'s', :'s', :'s', :'s'),
  ('routine_jane', :'jane', 'Small task', 0, 1, 1, 'mcp', 1, :old, :days_20, :'s', :'s', :'s', :'s', :'s', :'s', :'s', :'s'),
  ('routine_sam', :'sam', 'Original entity', 0, 1, 1, 'mcp', 1, :old, :old, :'s', :'s', :'s', :'s', :'s', :'s', :'s', :'s');
insert into gym_routine_entries (routine_id, position, exercise_id, rest_seconds, rest_seconds_present, sets_present)
  values ('routine_john', 1, 'back-squat', 90, true, true);
insert into gym_routine_entry_sets (routine_id, position, set_index, reps, weight_kg, reps_present, weight_kg_present)
  values ('routine_john', 1, 1, 5, 62.5, true, true), ('routine_john', 1, 2, null, null, false, false);
insert into gym_routine_entries (routine_id, position, exercise_id) select 'routine_long', n, 'back-squat' from generate_series(1, 51) n;
insert into gym_routine_entries (routine_id, position, exercise_id, rest_seconds_present) values
  ('routine_off_rest', 1, 'back-squat', true), ('routine_off_movement', 1, 'back squat', false), ('routine_off_target', 1, 'back-squat', false);
insert into gym_routine_entry_sets (routine_id, position, set_index, reps_present) values ('routine_off_target', 1, 1, true);
insert into gym_routine_creations (routine_id, user_id, routine, seq, rc, ru, snapshot_stamp)
  values ('routine_john', :'john', '{"name": "Big task"}', 2, :old, :old, :'s');
insert into gym_exercises (id, name, pattern, equipment, step_kg, created_by, seq, rc, ru, born, life_stamp, name_stamp, pattern_stamp,
    equipment_stamp, step_kg_stamp, aliases_stamp)
  values ('sled', 'John Doe sled', 'carry', 'other', 2.5, :'sam', 3, :old, :old, :'s', :'s', :'s', :'s', :'s', :'s', :'s');
insert into gym_exercise_names (user_id, exercise_id, name, equipment, load_count, seq, rc, ru, name_stamp, equipment_stamp, load_count_stamp, aliases_stamp)
  values (:'sam', 'deadlift', 'Big lift', 'barbell', 1, 4, :old, :old, :'s', :'s', :'s', :'s');
insert into gym_exercise_aliases (user_id, exercise_id, name, sync_positions) values
  (:'sam', 'deadlift', 'Small lift', '[0, 1]'), (:'sam', 'push-press', 'Big press', '[0, 1, 2, 3, 4]'), (:'sam', 'push-press', 'Small press', null),
  (:'sam', 'rope', '', null);

insert into gym_sessions (id, user_id, routine_id, history_routine_id, plan, started_at, finished_at, closed_by, display_name, plan_revision,
    routine_revision, seq, rc, ru, born, life_stamp, routine_id_stamp, history_routine_id_stamp, plan_stamp, plan_revision_stamp,
    routine_revision_stamp, started_at_stamp, finished_at_stamp, closed_by_stamp, display_name_stamp)
  select id, owner, null, null, plan, '2025-10-09', '2025-10-10', 'finish', null, 1, 1, 5, :old, ru, :'s', :'s', :'s', :'s', :'s', :'s', :'s', :'s', :'s', :'s', :'s'
  from (values
    ('workout_john', :'john'::uuid, :days_2, '{"routine": "Big task", "entries": [{"exerciseId": "back-squat", "restSeconds": 90,
      "sets": [{"reps": 5, "weightKg": 62.55}, {}]}, {"exerciseId": "plank"}]}'::jsonb),
    ('workout_sam', :'sam', :old, null)
  ) as workout (id, owner, ru, plan);
insert into gym_sets (id, session_id, user_id, exercise_id, set_number, weight_kg, reps, note, completed_at, seq, rc, ru, born, life_stamp,
    session_id_stamp, exercise_id_stamp, weight_kg_stamp, reps_stamp, note_stamp, completed_at_stamp) values
  ('set_john_1', 'workout_john', :'john', 'back-squat', 1, 62.5, 5, 'John Doe felt strong', '2025-10-09', 6, :old, :days_2, :'s', :'s', :'s', :'s', :'s', :'s', :'s', :'s'),
  ('set_john_2', 'workout_john', :'john', 'back-squat', 2, -10, 5, '', '2025-10-09', 7, :old, :days_3, :'s', :'s', :'s', :'s', :'s', :'s', :'s', :'s'),
  ('set_sam_1', 'workout_sam', :'sam', 'back-squat', 1, 62.5, 5, '', '2025-10-09', 6, :old, :old, :'s', :'s', :'s', :'s', :'s', :'s', :'s', :'s');
insert into gym_notes (id, user_id, position, title, body, ord, updated_at, seq, rc, ru, born, life_stamp, title_stamp, body_stamp, ord_stamp, updated_at_stamp) values
  ('note_john', :'john', 0, 'Big task', 'John Doe sleeps badly', 'a0V', '2025-10-09', 8, :old, :old, :'s', :'s', :'s', :'s', :'s', :'s'),
  ('note_sam', :'sam', 0, 'Big task', '', 'Zz', '2025-10-09', 8, :old, :old, :'s', :'s', :'s', :'s', :'s', :'s');
insert into gym_bodyweight (user_id, date_local, weight_kg, recorded_at, seq, rc, ru, life_stamp, kg_stamp, recorded_at_stamp)
  values (:'sam', '2025-01-01', 80, :old, 9, :old, :old, :'s', :'s', :'s');
insert into gym_preferences (user_id, seq, rc, ru, units_stamp, rest_seconds_stamp) values (:'john', 10, :old, :old, :'s', :'s');
insert into gym_proposals (id, routine_id, user_id, intent, base_revision, base_name, proposed_name, summary, changes, state, door,
    created_at, seq, rc, ru, born, life_stamp, routine_id_stamp, intent_stamp, proposed_name_stamp, summary_stamp, changes_stamp, door_stamp,
    connection_stamp, agent_stamp, thread_id_stamp, state_stamp, base_revision_stamp, base_name_stamp, change_count_stamp)
  values ('proposal_sam', 'routine_sam', :'sam', 'revise', 1, 'Big task', 'Big task', '', 1, 'applied', 'mcp', '2025-10-09', 11, :old, :old,
    :'s', :'s', :'s', :'s', :'s', :'s', :'s', :'s', :'s', :'s', :'s', :'s', :'s', :'s', :'s');
insert into gym_proposal_changes (proposal_id, position, user_id, kind, exercise_id, before_sets, before_rest_seconds, before_present,
    before_sets_present, before_rest_present, after_present)
  values ('proposal_sam', 1, :'sam', 'retargeted', 'back-squat', '[{"reps": 5}]', 90, true, true, true, true),
    ('proposal_off_sets', 1, :'sam', 'retargeted', 'back-squat', '[{"reps": 0}]', null, true, true, false, false),
    ('proposal_off_rest', 1, :'sam', 'retargeted', 'back-squat', null, 5, true, false, true, false),
    ('proposal_off_movement', 1, :'sam', 'kept', 'back squat', null, null, false, false, false, false);
insert into gym_proposal_changes (proposal_id, position, user_id, kind, exercise_id) select 'proposal_long', n, :'sam', 'kept', 'plank' from generate_series(1, 101) n;
insert into gym_workout_proposals (id, user_id, session_id, base_revision, change_count, summary, changes, door, connection, agent, state,
    seq, rc, ru, born, life_stamp, session_id_stamp, base_revision_stamp, change_count_stamp, summary_stamp, changes_stamp, door_stamp,
    connection_stamp, agent_stamp, thread_id_stamp, state_stamp)
  values ('proposal_workout', :'sam', 'workout_sam', 1, 1, '', '[{"kind": "retargeted", "exerciseId": "back-squat",
    "before": {"sets": [{"reps": 5}], "restSeconds": 90}, "after": {"sets": []}}]', 'ask', '', '', 'pending', 12, :old, :old,
    :'s', :'s', :'s', :'s', :'s', :'s', :'s', :'s', :'s', :'s', :'s', :'s');
insert into gym_threads (id, user_id, title, seq, rc, ru, born, life_stamp, title_stamp)
  values ('thread_sam', :'sam', 'Big task', 13, :old, :old, :'s', :'s', :'s');
insert into gym_messages (id, user_id, thread_id, role, replica, body, state, truncated, receipt, calls, pictures, at, seq, rc, ru, born,
    life_stamp, thread_id_stamp, role_stamp, replica_stamp, text_stamp, state_stamp, truncated_stamp, receipt_stamp, calls_stamp,
    pictures_stamp, at_stamp)
  values ('message_sam', :'sam', 'thread_sam', 'lifter', 'rp_0123456789abcdef0123456789abcdef', 'Sam Doe asks', 'completed', false, '{}', '[]',
    '[{"id": "picture_1", "mediaType": "image/jpeg", "localOnly": true}]', :old, 14, :old, :old,
    :'s', :'s', :'s', :'s', :'s', :'s', :'s', :'s', :'s', :'s', :'s', :'s');

insert into gym_write_receipts (kind, id, user_id, session_id, request_hash, sync_kind, sync_args) values
  ('set', 'set_1', :'john', 'workout_john', 'hash', null, null), ('set', 'set_2', :'john', 'workout_john', 'hash', null, null),
  ('set', 'set_3', :'john', 'workout_john', 'hash', null, null), ('session', 'start_1', :'john', 'workout_john', 'hash', 'starts', null),
  ('session', 'start_2', :'john', 'workout_john', 'hash', 'starts', null), ('session', 'import_1', :'john', 'workout_john', 'hash', 'imports', null),
  ('session', 'import_2', :'john', 'workout_john', 'hash', 'imports', '{}'), ('session', 'import_3', :'john', 'workout_john', 'hash', 'imports', '{}'),
  ('session', 'import_4', :'john', 'workout_john', 'hash', 'imports', '{}'), ('session', 'before_1', :'john', 'workout_john', 'hash', null, null);
insert into gym_correction_receipts (id, user_id, session_id, request_hash, sync_args) values
  ('correction_1', :'john', 'workout_john', 'hash', null), ('correction_2', :'john', 'workout_john', 'hash', null),
  ('correction_3', :'john', 'workout_john', 'hash', '{}'), ('correction_4', :'john', 'workout_john', 'hash', '{}'),
  ('correction_5', :'john', 'workout_john', 'hash', '{}');
insert into gym_proposal_applies select 'apply_' || n, :'john' from generate_series(1, 6) n;
insert into gym_workout_proposal_applies select 'apply_' || n, :'john' from generate_series(1, 7) n;
insert into gym_note_saves select 'save_' || n, :'john', '{}' from generate_series(1, 8) n;
insert into gym_exercise_updates select :'john', 'update_' || n, '{}', '{}' from generate_series(1, 9) n;

insert into journal_page (user_id, day, body, mood, stamp_actor, seq, rc, ru, mood_stamp, document_stamp_stamp, body_rev, body_merged) values
  (:'john', '2025-01-01', 'John Doe wrote this', 5, 'r_a', 90, :old, :days_20, :'s', :'s', 90, false),
  (:'jane', '2025-01-01', 'Jane Doe wrote this', null, '', 90, :old, :days_60, null, :'s', 90, false),
  (:'kim', '2025-01-01', e' \\t\\n\\u00a0', 0, '', 90, :old, :days_5, :'s', :'s', 90, false),
  (:'sam', '2025-01-01', 'Sam Doe wrote this', null, '', 90, :old, :old, null, :'s', 90, false);
insert into journal_page_revision (user_id, day, body, engine_rev, superseded_at) values
  (:'john', '2025-01-01', 'John Doe wrote', 1, '2025-10-09'), (:'john', '2025-01-01', repeat('a', 131073), 2, '2025-10-09'),
  (:'john', '2025-01-02', 'gone', 3, '2025-10-09'), (:'john', '2025-01-02', 'gone', 4, '2025-10-09'), (:'jane', '2025-01-02', 'gone', 5, '2025-10-09'),
  (:'jane', '2025-01-01', 'Jane Doe wrote', 90, '2025-10-09');
insert into journal_sync_state (user_id, placeholder, placeholder_stamp, seq, rc, ru) values
  (:'john', 'retired', :'s', 91, :old, :old), (:'kim', 'John Doe', :'s', 91, :old, :old);
insert into sync_spent (scope_key, type, id, born, life_stamp, seq) values
  ('acct:' || :'john' || '/gym', 'set', 'set_gone_1', :'s', :'s', 20), ('acct:' || :'john' || '/gym', 'exercise', 'cord', :'s', :'s', 21),
  ('acct:' || :'john' || '/gym', 'weighin', '2025-01-01', null, :'s', 22), ('acct:' || :'john' || '/gym', 'set', 'set_gone_2', :'s', :'s', 23),
  ('acct:' || :'jane' || '/gym', 'set', 'set_gone_2', :'s', :'s', 20), ('acct:' || :'jane' || '/gym', 'routine', 'routine_taken', :'s', :'s', 21);

insert into ai_consent (user_id, feature, answer, answered_at_ms, stored_at_ms) values
  (:'john', 'echoes', 'on', 1, 1), (:'jane', 'echoes', 'on', 1, 1), (:'sam', 'echoes', 'off', 1, 1), (:'kim', 'coach', 'on', 1, 1);
insert into journal_span (user_id, span_id, day, ord, lo, hi, text, text_sha256, vector, embed_version)
  select owner::uuid, n, '2025-01-01', n, 0, 1, 'John Doe wrote this', '', '', 'v1'
  from (values (:'john', 5), (:'jane', 2)) as held (owner, spans), generate_series(1, spans) as n;

update users set oauth_generation = 1 where id = :'jane';
insert into oauth_grants (user_id, client_id, granted_ms, last_used_ms) values (:'sam', 'granted', 1, 1);
insert into oauth_tokens (token_hash, refresh_hash, client_id, user_id, resource, expires_ms, refresh_expires_ms, account_generation, rotated_ms) values
  ('in_use', 'r1', 'claude', :'john', 'https://api.example.test/mcp', :future, null, 0, null),
  ('refreshable', 'r2', 'claude', :'john', 'https://api.example.test/mcp', 1, :future, 0, null),
  ('another_app', 'r3', 'chatgpt', :'john', 'https://api.example.test/mcp', :future, null, 0, null),
  ('another_person', 'r4', 'claude', :'jane', 'https://api.example.test/mcp', :future, null, 1, null),
  ('of_an_older_generation', 'r5', 'claude', :'jane', 'https://api.example.test/mcp', :future, null, 0, null),
  ('expired', 'r6', 'expired', :'john', 'https://api.example.test/mcp', 1, 1, 0, null),
  ('rotated', 'r7', 'rotated', :'john', 'https://api.example.test/mcp', 0, :future, 0, 1),
  ('of_the_bare_origin', 'r10', 'gemini', :'jane', 'https://api.example.test', :future, null, 1, null),
  ('of_roadmap', 'r8', 'roadmap', :'john', 'https://api.example.test/roadmap/mcp', :future, null, 0, null),
  ('granted', 'r9', 'granted', :'sam', 'https://api.example.test/mcp', :future, null, 0, null);

update gym_exercises set name = 'John Doe squat' where id = 'back-squat';
delete from gym_exercises where id in ('plank', 'dip');
insert into gym_exercises (id, name, pattern, equipment) select 'extra-' || n, 'Extra', 'core', 'other' from generate_series(1, 3) n;

insert into sessions (token_hash, user_id, expires_ms, user_agent, last_seen_ms, revoked_ms) values
  ('iphone_1', :'john', :future, 'Windmill/412 CFNetwork/3826 Darwin/27.0', :days_2, null),
  ('iphone_2', :'jane', :future, 'Windmill/412 CFNetwork/3826 Darwin/27.0', :days_2, null),
  ('iphone_3', :'jane', :future, 'Windmill/400 CFNetwork/3826.100.1 Darwin/27.0.0', :days_2, null),
  ('iphone_4', :'sam', :future, 'Windmill/John Doe CFNetwork/3826 Darwin/27.0', :days_2, null),
  ('iphone_5', :'sam', :future, 'Windmill/412 CFNetwork/3826 Darwin/27.0 John Doe', :days_2, null),
  ('android', :'kim', :future, 'okhttp/4.12.0', :days_20, null), ('browser', :'john', :future, 'Mozilla/5.0', :days_20, null),
  ('other', :'john', :future, 'John Doe''s phone', :days_20, null), ('long_unseen', :'sam', :future, 'Mozilla/5.0', :days_60, null),
  ('signed_out', :'sam', :future, 'Mozilla/5.0', :days_2, 1);
insert into events (ts, session_key, user_id, name, props)
  select to_timestamp(at_ms / 1000.0), install, owner::uuid, 'app_started', props::jsonb
  from (values
    (:days_3, 'install_1', :'john', '{"platform": "ios", "version": "0.1.0", "build": "400", "environment": "production"}'),
    (:days_2, 'install_1', :'john', '{"platform": "ios", "version": "0.2.0", "build": "412", "environment": "production"}'),
    (:days_2, 'install_2', :'jane', '{"platform": "ios", "version": "0.2.0", "build": "412", "environment": "production"}'),
    (:days_5, 'install_3', :'jane', '{"platform": "ios", "version": "0.2.0", "build": "412", "environment": "production"}'),
    (:days_5, 'install_4', :'john', '{"platform": "ios", "version": "0.3.0", "build": "1", "environment": "development"}'),
    (:days_5, 'install_5', :'john', '{"platform": "ios", "version": "John Doe", "build": "412", "environment": "production"}'),
    (:days_20, 'install_6', :'kim', '{"platform": "android", "app_version": "0.1.0", "build": "57", "environment": "production"}'),
    (:days_60, 'install_7', :'sam', '{"platform": "ios", "version": "0.0.9", "build": "9", "environment": "production"}'),
    (:days_2, 'install_8', null, '{"platform": "ios", "version": "0.0.9", "build": "9", "environment": "production"}'),
    (:days_2, 'install_9', :'sam', '{"screen": "gym"}')
  ) as sent (at_ms, install, owner, props);
"""

LONG = "x" * 241
OFF_PLANS = [
    [], {"routine": "Big task"}, {"entries": []}, {"routine": LONG, "entries": []}, {"routine": "", "entries": [], "rpe": 1},
    {"routine": "", "entries": [{"exerciseId": "back-squat"}] * 51}, {"routine": "", "entries": [{"restSeconds": 90}]},
    {"routine": "", "entries": [{"exerciseId": "back squat"}]}, {"routine": "", "entries": [{"exerciseId": "plank", "restSeconds": 5}]},
    {"routine": "", "entries": [{"exerciseId": "plank", "sets": 3}]}, {"routine": "", "entries": [{"exerciseId": "plank", "sets": [{}] * 21}]},
    {"routine": "", "entries": [{"exerciseId": "plank", "sets": [{"reps": 0}]}]}, {"routine": "", "entries": [{"exerciseId": "plank", "sets": [{"weightKg": 0.005}]}]},
    {"routine": "", "entries": [{"exerciseId": "plank", "sets": [{"reps": 5, "rpe": 8}]}]}, {"routine": "", "entries": [{"exerciseId": "plank", "note": "John Doe"}]},
]
# Copies of Sam's whole records, each with the columns named here changed: one list of copies for each rule they break.
BROKEN = {
    "gym_routines where id = 'routine_sam'": [
        [{"seq": None, "born": None, "life_stamp": None}], [{"id": "short"}], [{"seq": 101}, {"seq": 0}], [{"born": None}],
        [{"rc": FUTURE}, {"ru": FUTURE}, {"name_stamp": f"{FUTURE}:0:srv"}], [{"name_stamp": "0:0:"}], [{"name_stamp": "John Doe"}],
        [{"id": "routine_taken"}], [{"name": ""}, {"name": LONG}, {"name": "é" * 121}], [{"position": -1}], [{"revision": 0}],
        [{"created_entries": None}], [{"created_door": None}],
        [{"name": "", "position": -2}], [{"id": "routine_long"}], [{"id": "routine_off_rest"}, {"id": "routine_off_movement"}, {"id": "routine_off_target"}]],
    "gym_routine_creations where routine_id = 'routine_john'": [[{"routine_id": "routine_vast", "routine": "x" * 1048576}]],
    "gym_exercises where id = 'sled'": [[{"name": ""}], [{"step_kg": 0}], [{"id": "rope"}]],
    "gym_exercise_names where user_id = :'sam' and exercise_id = 'deadlift'": [
        [{"exercise_id": "bench-press", "name": None}], [{"exercise_id": "push-up", "equipment": None}], [{"exercise_id": "pull-up", "load_count": None}],
        [{"exercise_id": "push-press"}]],
    "gym_sessions where id = 'workout_sam'": [
        [{"routine_id": "short"}], [{"history_routine_id": "short"}], [{"plan": plan} for plan in OFF_PLANS], [{"plan_revision": None}],
        [{"routine_revision": 0}], [{"started_at": "1969-12-31"}], [{"finished_at": None}], [{"closed_by": None}], [{"display_name": LONG}]],
    "gym_sets where id = 'set_sam_1'": [
        [{"session_id": "workout_gone"}, {"session_id": "workout_john"}, {"session_id_stamp": None}], [{"exercise_id": "back squat"}],
        [{"note": "x" * 4001}], [{"completed_at": "1969-12-31"}]],
    "gym_notes where id = 'note_sam'": [
        [{"position": 1, "ord": None}, {"position": 2, "ord": "a"}, {"position": 3, "ord": "a00"}, {"position": 4, "ord": "a0-"},
         {"position": 5, "ord": "A" + "0" * 26}], [{"position": 6, "updated_at": "1969-12-31"}]],
    "gym_bodyweight where user_id = :'sam' and date_local = '2025-01-01'": [
        [{"date_local": "2025-01-02", "recorded_at": -1}], [{"date_local": "2025-01-03", "kg_stamp": LATER}, {"date_local": "2025-01-04", "kg_stamp": None}]],
    "gym_proposals where id = 'proposal_sam'": [
        [{"routine_id": "short"}], [{"base_revision": 0}], [{"base_name": LONG}], [{"changes": -1}], [{"proposed_name": LONG}],
        [{"summary": "x" * 401}], [{"connection": "x" * 129}], [{"agent": "é" * 65}], [{"thread_id": "short"}],
        [{"superseded_by_stamp": STAMP}], [{"settled_at_stamp": STAMP}],
        [{"id": "proposal_long"}], [{"id": "proposal_off_sets"}, {"id": "proposal_off_rest"}, {"id": "proposal_off_movement"}]],
    "gym_workout_proposals where id = 'proposal_workout'": [
        [{"session_id": None}], [{"base_revision": None}], [{"change_count": None}], [{"summary": None}],
        [{"changes": None}, {"changes": {}}, {"changes": [{"kind": "John Doe", "exerciseId": "plank"}]},
         {"changes": [{"kind": "added", "exerciseId": "plank", "after": {"sets": [{"reps": 101}]}}]}],
        [{"door": None}], [{"connection": None}], [{"agent": None}], [{"thread_id": "short"}], [{"state": None}],
        [{"superseded_by_stamp": STAMP}], [{"settled_at_stamp": STAMP}]],
    "gym_threads where id = 'thread_sam'": [[{"title": ""}, {"title": None}, {"title": "x" * 8001}]],
    "gym_messages where id = 'message_sam'": [
        [{"thread_id": "thread_gone"}], [{"role": "John Doe"}], [{"replica": "short"}], [{"body": None}, {"body": "x" * 131073}],
        [{"state": "John Doe"}], [{"truncated": None}], [{"receipt": "x" * 16384}], [{"calls": None}],
        [{"pictures": [{"id": "picture_1"}]}, {"pictures": [{"id": "picture_1", "mediaType": "image/png"}] * 2}], [{"at": None}]],
    "journal_page where user_id = :'sam' and day = '2025-01-01'": [
        [{"day": "2025-02-01", "body": "é" * 65537}, {"day": "2025-02-02", "body": "x" * 1048577}], [{"day": "2025-02-03", "body_rev": 91}],
        [{"day": "2025-02-04", "stamp_counter": 4294967296}]],
}
EXPECTED = """WHAT GYM AND JOURNAL HOLD IN PRODUCTION

Whom does the switch meet, and does "no way back" still read right?
Decides gym-service.md 15.2 (R-10) and journal-service.md 15 (R-11). The owner's own accounts are among these.
        3  accounts hold gym records
        1  accounts changed a gym record in the last 7 days
        2  accounts changed a gym record in the last 30 days
        3  accounts hold written journal pages
        1  accounts changed a page in the last 7 days
        2  accounts changed a page in the last 30 days
        3  accounts changed a page in the last 90 days
        3  accounts changed either in the last 30 days

When is it quiet? On how many of the last 28 days someone changed a gym record or a page in each hour.
Decides the hour of the window, gym-service.md 15.1. A record changed again counts at its last change alone, and a deletion does not count.
        0  00:00 to 00:59 UTC
        0  01:00 to 01:59 UTC
        0  02:00 to 02:59 UTC
        0  03:00 to 03:59 UTC
        0  04:00 to 04:59 UTC
        0  05:00 to 05:59 UTC
        2  06:00 to 06:59 UTC
        0  07:00 to 07:59 UTC
        0  08:00 to 08:59 UTC
        0  09:00 to 09:59 UTC
        0  10:00 to 10:59 UTC
        0  11:00 to 11:59 UTC
        0  12:00 to 12:59 UTC
        0  13:00 to 13:59 UTC
        0  14:00 to 14:59 UTC
        0  15:00 to 15:59 UTC
        0  16:00 to 16:59 UTC
        0  17:00 to 17:59 UTC
        0  18:00 to 18:59 UTC
        0  19:00 to 19:59 UTC
        0  20:00 to 20:59 UTC
        2  21:00 to 21:59 UTC
        0  22:00 to 22:59 UTC
        0  23:00 to 23:59 UTC

What does the copy carry, and how much of it would the import refuse?
Decides how long the window is, gym-service.md 15.1, and what an admission mends before the copy, section 9 of both.
  records   refused
       26        23  routines
        2         1  routines as they were first created
        4         3  movements people made
        5         4  names people gave seed movements
       25        23  workouts
        9         6  sets
        8         6  notes for Coach
        4         3  weigh-ins
        1         0  gym settings
       16        15  proposed routine changes
       16        15  proposed workout changes
        4         3  Coach conversations
       13        12  Coach messages
        8         4  journal pages
        2         1  journal first-run states
        6         5  overwritten journal texts
        6         2  ids of deleted records
        7         3  accounts' heads, one for each product

Which rules do the refused ones break? A record can break several.
Decides what the admissions mend, gym-service.md 9.
        3  routines: a line that is off its shape
        4  routines: a name that is empty or past 240 bytes
        2  routines: a number outside its account's order
        2  routines: a position below 0
        1  routines: a revision below 1
        1  routines: a stamp that does not read as one
        3  routines: a time ahead of the clock
        1  routines: an id its type does not take
        1  routines: an id that is also among the deleted ones
        1  routines: an unset stamp
        1  routines: more than 50 lines
        1  routines: never numbered by the sync engine, so the copy would leave it behind
        1  routines: no count of its first lines, or one below 0
        1  routines: no door it was created through
        1  routines: no stamp of its birth or of its life
        1  routines as they were first created: a snapshot that may be past the 1,048,576 bytes of a record
        1  movements people made: a name that is empty or past 240 bytes
        1  movements people made: a step outside 0.01 to 99.99 kg
        1  movements people made: more than 5 former names, or one that is empty or past 240 bytes
        1  names people gave seed movements: a name that is absent, empty or past 240 bytes
        1  names people gave seed movements: more than 5 former names, or one that is empty or past 240 bytes
        1  names people gave seed movements: no equipment where it sets one
        1  names people gave seed movements: no load count where it sets one
        1  workouts: a name past 240 bytes
        1  workouts: a past routine whose id is off its pattern
       15  workouts: a plan that is off its shape
        1  workouts: a routine whose id is off its pattern
        1  workouts: a start before 1970
        1  workouts: no finish where it sets one, or one before 1970
        1  workouts: no plan revision where it sets one, or one below 1
        1  workouts: no routine revision where it sets one, or one below 1
        1  workouts: no word on how it was closed where it sets one
        1  sets: a movement whose id is off its pattern
        1  sets: a note past 4,000 bytes
        1  sets: a time before 1970
        3  sets: a workout that is absent from the account
        5  notes for Coach: a place in the list that is not an order key
        1  notes for Coach: a time before 1970
        1  weigh-ins: a time before 1970
        2  weigh-ins: parts written at different stamps
        1  proposed routine changes: a base name past 240 bytes
        1  proposed routine changes: a base revision below 1
        3  proposed routine changes: a change that is off its shape
        1  proposed routine changes: a connection past 128 bytes
        1  proposed routine changes: a conversation whose id is off its pattern
        1  proposed routine changes: a count of changes below 0
        1  proposed routine changes: a proposed name past 240 bytes
        1  proposed routine changes: a routine whose id is off its pattern
        1  proposed routine changes: a successor that is absent or whose id is off its pattern
        1  proposed routine changes: a summary past 400 bytes
        1  proposed routine changes: an agent's name past 64 characters
        1  proposed routine changes: more than 100 changes
        1  proposed routine changes: no time it was settled where it sets one, or one before 1970
        1  proposed workout changes: a connection that is absent or past 128 bytes
        1  proposed workout changes: a conversation whose id is off its pattern
        1  proposed workout changes: a successor that is absent or whose id is off its pattern
        1  proposed workout changes: a summary that is absent or past 400 bytes
        1  proposed workout changes: a workout that is absent or whose id is off its pattern
        1  proposed workout changes: an agent's name that is absent or past 64 characters
        4  proposed workout changes: changes that are off their shape
        1  proposed workout changes: no base revision, or one below 1
        1  proposed workout changes: no count of changes, or one below 0
        1  proposed workout changes: no door
        1  proposed workout changes: no state
        1  proposed workout changes: no time it was settled where it sets one, or one before 1970
        3  Coach conversations: a title that is absent, empty or past 8,000 bytes
        1  Coach messages: a conversation that is absent from the account
        1  Coach messages: a device whose id is absent or off its pattern
        1  Coach messages: a receipt that is absent or may be past 16,384 bytes
        1  Coach messages: a role that is neither the lifter's nor Coach's
        1  Coach messages: a state it does not know
        2  Coach messages: a text that is absent or past 131,072 bytes
        1  Coach messages: a time that is absent or before 1970
        1  Coach messages: calls that are absent or may be past 32,768 bytes
        1  Coach messages: no word on whether it was cut short where it sets one
        2  Coach messages: pictures that are off their shape
        1  journal pages: a text numbered outside the page's order
        2  journal pages: a text past 131,072 bytes
        1  journal pages: a writing stamp outside its bounds
        1  journal first-run states: a state that is neither pending nor retired
        3  overwritten journal texts: a day with no page, which the copy adds blank
        1  overwritten journal texts: a number that does not come before its page's text
        1  overwritten journal texts: a text past 131,072 bytes
        2  ids of deleted records: an id that is also among the deleted ones
        1  accounts' heads, one for each product: a count of notes other than the notes it holds
        1  accounts' heads, one for each product: a mark that it is dead
        1  accounts' heads, one for each product: a mark that it is open, which only a roadmap's tree may be
        1  accounts' heads, one for each product: an owner whose name is past 320 bytes

How many receipts does the copy carry, and how many keep an old hash because they kept no request?
Decides how long the window is, gym-service.md 15.1, and what the copy marks, section 6.4.
        3  sets
        2  workout starts
        4  workout imports
        1  of those imports kept no request
        1  workout starts or imports from before the engine, which do not say which and kept no request
        5  workout corrections
        2  of those corrections kept no request
        6  routine changes applied
        7  workout changes applied
        8  notes saved by Coach
        9  movements updated by an agent

Do journal texts pass the limit of 131,072 bytes?
Decides whether the import learns to take a longer text, journal-service.md 9 (L-3).
        2  pages
        1  of those pages also pass 1,048,576 bytes, more than any record may take, so L-3 alone does not carry them
        1  overwritten texts

How many blank pages does the copy add?
Decides journal-service.md 9: an overwritten text needs its day's page to stand under.
        2  blank pages
        3  overwritten texts stand on those days

How many passages does Echoes hold in memory?
Decides journal-service.md 7.5: a page is judged against the account's newest 20,000.
        2  accounts have Echoes on
        5  passages in the account that holds the most

Whose connections to /mcp end at the switch?
Decides who is told to connect again, gym-service.md 7: tokens in use that no grant stands behind.
        5  tokens
        4  connections, each an account and an app
        2  accounts

Are the seed movements the ones the service will compile in?
Decides whether production is mended before the copy, gym-service.md 5.3.
        1  seeds have another name, pattern, equipment, step or load count
        2  seeds are missing
        3  seeds are not in the list

Which app builds still sync?
Decides how many people hear 426 at the switch, journal-service.md 15: everyone whose app is not yet the version 17 one.
By the server's own record, the devices signed in and seen in the last 30 days, an iPhone at the build it last used:
        1  Android phones (accounts: 1)
        1  browsers (accounts: 1)
        1  devices of another kind (accounts: 1)
        1  iPhones on build 400 (accounts: 1)
        2  iPhones on a build they do not name (accounts: 1)
        2  iPhones on build 412 (accounts: 2)
By the apps' own word in their events, the version each signed-in phone last named in those days:
        1  Android 0.1.0 build 57 (accounts: 1)
        1  iPhone 0.3.0 build 1, not a released build (accounts: 1)
        1  iPhone of a build it does not name (accounts: 1)
        3  iPhone 0.2.0 build 412 (accounts: 2)

How much memory do PostgreSQL (windmill-db-1) and the services take? Docker's answer, asked before the census, ends it.
The second figure of each line is the limit, or the whole host's memory where a service has none.
Decides journal-service.md 8.1 (R-6) and gym-service.md 15.3, once roadmap's service has cut over.
"""


def command(arguments, **options):
    result = subprocess.run(arguments, capture_output=True, text=True, **options)
    if result.returncode:
        raise RuntimeError(f"{Path(arguments[0]).name} failed: {result.stderr}")
    return result.stdout


class GymJournalCensusTest(unittest.TestCase):
    maintenance = os.environ.get("DATABASE_URL", "postgresql:///postgres?host=/tmp")
    maxDiff = None

    @classmethod
    def setUpClass(cls):
        cls.database = cls.create_database()
        today = datetime.datetime.now(datetime.timezone.utc).replace(hour=0, minute=0, second=0, microsecond=0)
        at = lambda days, hour: int((today - datetime.timedelta(days=days, hours=-hour)).timestamp() * 1000)
        variables = {"john": JOHN, "jane": JANE, "sam": SAM, "kim": KIM, "s": STAMP, "old": OLD, "future": FUTURE, "days_2": at(2, 6),
                     "days_3": at(3, 6), "days_5": at(5, 21), "days_20": at(20, 21), "days_60": at(60, 9)}
        copies = []
        for source, rules in BROKEN.items():
            table, whole = source.split(" where ")
            for number, changes in enumerate(change for rule in rules for change in rule):
                named = {"id": f"{table}_{number}"} if whole.startswith("id = ") else {}
                changed = json.dumps({**named, **changes}).replace("'", "''")
                copies.append(f"insert into {table} select (jsonb_populate_record(held, '{changed}')).* from {table} as held where {whole};")
        command(["psql", cls.database, "-Xq", "-v", "ON_ERROR_STOP=1", *(f"-v{name}={value}" for name, value in variables.items())],
                input="set session_replication_role = replica;\n" + WHOLE + "\n".join(copies))

    @classmethod
    def create_database(cls):
        name = "wm_gym_journal_census_" + uuid.uuid4().hex[:12]
        command(["createdb", "--maintenance-db=" + cls.maintenance, name])
        cls.addClassCleanup(command, ["dropdb", "--maintenance-db=" + cls.maintenance, name])
        parts = urlsplit(cls.maintenance)
        database = urlunsplit(parts._replace(path="/" + name))
        if not parts.netloc:
            database = parts.scheme + ":///" + name + ("?" + parts.query if parts.query else "")
        command(["psql", database, "-Xq", "-v", "ON_ERROR_STOP=1", "-f", str(SCHEMA)])
        return database

    def census(self, text):
        result = subprocess.run(["psql", self.database, "-X"], input=text, capture_output=True, text=True)
        return result.returncode, result.stdout, result.stderr

    def altered(self, before, after):
        text = CENSUS.read_text()
        self.assertEqual(1, text.count(before))
        return text.replace(before, after)

    def test_the_census_counts_what_every_account_holds_and_says_nothing_else(self):
        self.assertEqual((0, EXPECTED, ""), self.census(CENSUS.read_text()))

    def test_a_write_added_anywhere_in_the_census_fails(self):
        write = "insert into schema_steps values ('big-task', 1);"
        begin, end = "\nbegin;\n", "\nrollback;\n"
        for place, text, code in (("first", self.altered(begin, begin + write + "\n"), "25006"),
                                  ("last", self.altered(end, "\n" + write + end), "25006"),
                                  ("after its transaction", self.altered(end, end + write + "\n"), "25006"),
                                  ("to a program of the host", self.altered(end, "\ncopy (select 1) to program 'cat';" + end), "42501")):
            with self.subTest(place=place):
                status, _, errors = self.census(text)
                self.assertEqual((3, f"ERROR:  {code}\n"), (status, errors))

    def test_a_query_that_runs_long_ends_the_census(self):
        text = self.altered("set statement_timeout = '30s';", "set statement_timeout = '100ms';").replace("\nbegin;\n", "\nbegin;\nselect pg_sleep(60);\n")
        self.assertEqual((3, "", "ERROR:  57014\n"), self.census(text))

    def test_the_census_gives_up_on_a_table_that_someone_holds(self):
        with subprocess.Popen(["psql", self.database, "-Xqt"], stdin=subprocess.PIPE, stdout=subprocess.PIPE, text=True) as holder:
            holder.stdin.write("begin; lock table gym_sets in access exclusive mode;\n\\echo held\n")
            holder.stdin.flush()
            self.assertEqual("held\n", holder.stdout.readline())
            outcome = self.census(CENSUS.read_text())
            holder.stdin.close()
        self.assertEqual((3, "", "ERROR:  55P03\n"), outcome)

    def run_step(self, census):
        directory = tempfile.TemporaryDirectory()
        self.addCleanup(directory.cleanup)
        work = Path(directory.name)
        for folder in ("bin", "host/windmill", "runner", ".github/ops"):
            (work / folder).mkdir(parents=True)
        (work / ".github/ops" / CENSUS.name).write_text(census)
        command(["openssl", "req", "-x509", "-newkey", "rsa:2048", "-nodes", "-days", "1", "-subj", "/CN=census",
                 "-keyout", str(work / "private.pem"), "-out", str(work / ".github/ops/inventory-recipient.pem")])
        stand_ins = {
            "ssh": 'for last; do :; done\ncd "$HOST" && HOME="$HOST" exec sh -c "$last"\n',
            "docker": 'printf "%s\\n" "$*" >> "$HOST/docker.log"\n'
                      'case "$1" in compose) exec psql "$DATABASE" -X ;; stats) echo "95.2MiB / 3.8GiB  windmill-db-1" ;; esac\n'}
        for name, script in stand_ins.items():
            (work / "bin" / name).write_text("#!/bin/sh\n" + script)
            (work / "bin" / name).chmod(0o755)

        step = WORKFLOW.read_text().split("      - name: Count what gym and journal hold", 1)[1].split("\n\n      - name: ", 1)[0]
        result = subprocess.run(["bash", "-e", "-c", textwrap.dedent(step.split("        run: |\n", 1)[1])], cwd=work, capture_output=True, text=True,
                                env={**os.environ, "PATH": f"{work / 'bin'}{os.pathsep}{os.environ['PATH']}", "RUNNER_TEMP": str(work / "runner"),
                                     "SSH_KEY": "key", "SSH_HOST": "host", "SSH_USER": "deploy", "HOST": str(work / "host"), "DATABASE": self.database})
        return work, result

    def test_the_workflow_seals_every_census_at_one_size_and_logs_its_digest_alone(self):
        work, result = self.run_step(CENSUS.read_text())
        self.assertEqual("", result.stderr)
        sealed = work / "runner/gym-journal-census/counts.pem"
        self.assertEqual(f"{hashlib.sha256(sealed.read_bytes()).hexdigest()}  counts.pem\n", result.stdout)
        self.assertEqual([sealed], list(sealed.parent.iterdir()))
        self.assertEqual("stats --no-stream --format {{.MemUsage}}  {{.Name}}\ncompose exec -T db psql -U windmill -d windmill -X\n",
                         (work / "host/docker.log").read_text())

        opened = command(["openssl", "smime", "-decrypt", "-binary", "-inform", "PEM", "-inkey", str(work / "private.pem"), "-in", str(sealed)])
        self.assertEqual(65537, len(opened))
        self.assertEqual(EXPECTED + "95.2MiB / 3.8GiB  windmill-db-1", opened.rstrip())

    def test_a_census_that_fails_seals_nothing_and_logs_a_code_where_the_message_quotes_a_name(self):
        text = self.altered("\nrollback;\n", "\nselect name::int from users;\nrollback;\n")
        self.assertIn('"John Doe"', self.census(text.replace("\\set VERBOSITY sqlstate\n", ""))[2])

        work, result = self.run_step(text)
        self.assertNotEqual(0, result.returncode)
        self.assertEqual(("", "ERROR:  22P02\n"), (result.stdout, result.stderr))
        self.assertEqual([], list((work / "runner/gym-journal-census").iterdir()))


if __name__ == "__main__":
    parser = argparse.ArgumentParser()
    parser.add_argument("--maintenance-db", default=GymJournalCensusTest.maintenance)
    arguments, remaining = parser.parse_known_args()
    GymJournalCensusTest.maintenance = arguments.maintenance_db
    unittest.main(argv=[__file__, *remaining])
