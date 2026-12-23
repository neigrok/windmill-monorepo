-- Drops everything old_products.sql made, once a product's service holds it: the switch day's last step, run by hand after
-- each copy has been checked (deploy/README.md), and never by a deploy. It names every table and asks for no cascade, so
-- something outside this list that still leans on one refuses the drop. All of it goes or none; a repeat finds nothing.
--
--   psql "$DATABASE_URL" -v ON_ERROR_STOP=1 -f backend/db/drop_old_products.sql

begin;

drop view if exists
  funnel_weekly_signups, funnel_weekly_activation, funnel_activation, funnel_shares, funnel_returns, funnel_landing;

drop table if exists
  gym_bodyweight, gym_correction_receipts, gym_exercise_aliases, gym_exercise_names, gym_exercise_updates,
  gym_exercises, gym_log_share_sessions, gym_log_shares, gym_messages, gym_note_saves, gym_notes, gym_preferences,
  gym_proposal_applies, gym_proposal_changes, gym_proposals, gym_routine_creations, gym_routine_entries,
  gym_routine_entry_sets, gym_routines, gym_session_shares, gym_sessions, gym_set_revisions, gym_sets, gym_threads,
  gym_workout_proposal_applies, gym_workout_proposals, gym_write_receipts, journal_claim_receipts,
  journal_content_clock, journal_echo, journal_echo_dismissal, journal_echo_offer_dismissal, journal_echo_signal,
  journal_nudge, journal_nudge_day, journal_page, journal_page_curation, journal_page_revision, journal_span,
  journal_sync_state, node_progress, org_members, orgs, owed_roadmap_calls, reminder_subscription, reminder_week,
  roadmap_coach_messages, roadmap_coach_proposals, roadmap_coach_threads, roadmap_coach_write_fates, roadmap_edges,
  roadmap_kinds, roadmap_metas, roadmap_nodes, roadmap_pointers, roadmap_progress, roadmap_step_links,
  roadmap_step_notes, roadmap_step_notes_revisions, roadmap_subtasks, roadmap_trees, sync_meta, sync_replicas,
  sync_requests, sync_results, sync_scopes, sync_spent, tree_edges, tree_kinds, tree_nodes, tree_og_images,
  tree_og_videos, tree_ops, trees;

drop sequence if exists journal_span_id_seq;
drop function if exists trees_place(), trees_place_fixed();

drop index if exists ai_consent_turned_on;
alter table sessions drop column if exists sync_replica, drop column if exists ip;

commit;
