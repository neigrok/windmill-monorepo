--
-- PostgreSQL database dump
--


-- Dumped from database version 14.23 (Homebrew)
-- Dumped by pg_dump version 14.23 (Homebrew)

SET statement_timeout = 0;
SET lock_timeout = 0;
SET idle_in_transaction_session_timeout = 0;
SET client_encoding = 'UTF8';
SET standard_conforming_strings = on;
SELECT pg_catalog.set_config('search_path', '', false);
SET check_function_bodies = false;
SET xmloption = content;
SET client_min_messages = warning;
SET row_security = off;

--
-- Data for Name: users; Type: TABLE DATA; Schema: public; Owner: -
--

INSERT INTO public.users (id, email, name, created_at, oauth_generation, deleted_at, closes_at) VALUES ('00000000-0000-4000-8000-00000000000a', 'johndoephone@example.com', 'John Doe', '2026-01-01 00:00:00+00', 0, NULL, NULL);
INSERT INTO public.users (id, email, name, created_at, oauth_generation, deleted_at, closes_at) VALUES ('00000000-0000-4000-8000-00000000000b', 'janedoephone@example.com', 'Jane Doe', '2026-01-01 00:00:00+00', 0, NULL, NULL);
INSERT INTO public.users (id, email, name, created_at, oauth_generation, deleted_at, closes_at) VALUES ('00000000-0000-4000-8000-00000000000c', 'nonamephone@example.com', '', '2026-01-01 00:00:00+00', 0, NULL, NULL);
INSERT INTO public.users (id, email, name, created_at, oauth_generation, deleted_at, closes_at) VALUES ('00000000-0000-4000-8000-00000000000d', 'jackdoephone@example.com', 'Jack Doe', '2026-01-01 00:00:00+00', 0, NULL, NULL);


--
-- Data for Name: ai_consent; Type: TABLE DATA; Schema: public; Owner: -
--

INSERT INTO public.ai_consent (user_id, feature, answer, answered_at_ms, stored_at_ms) VALUES ('00000000-0000-4000-8000-00000000000a', 'echoes', 'on', 1798048569172, 1798048569173);
INSERT INTO public.ai_consent (user_id, feature, answer, answered_at_ms, stored_at_ms) VALUES ('00000000-0000-4000-8000-00000000000b', 'echoes', 'off', 1798048569195, 1798048569195);
INSERT INTO public.ai_consent (user_id, feature, answer, answered_at_ms, stored_at_ms) VALUES ('00000000-0000-4000-8000-00000000000d', 'echoes', 'on', 1798048569199, 1798048569199);


--
-- Data for Name: journal_page; Type: TABLE DATA; Schema: public; Owner: -
--

INSERT INTO public.journal_page (user_id, day, body, mood, energy, source, stamp_ms, stamp_counter, stamp_actor, updated_at, seq, rc, ru, mood_stamp, energy_stamp, source_stamp, document_stamp_stamp, body_rev, body_merged) VALUES ('00000000-0000-4000-8000-00000000000a', '2026-01-05', 'Slept well.

Walked to the river before work, and it was still dark.', 7, 3, 'typed', 1798048569181, 2, 'johndoephone', '2026-12-23 17:56:09.181+00', 3, 1798048569179, 1798048569181, '1798048569181:0:srv', '1798048569181:0:srv', '1798048569181:0:srv', '1798048569181:0:srv', 3, false);
INSERT INTO public.journal_page (user_id, day, body, mood, energy, source, stamp_ms, stamp_counter, stamp_actor, updated_at, seq, rc, ru, mood_stamp, energy_stamp, source_stamp, document_stamp_stamp, body_rev, body_merged) VALUES ('00000000-0000-4000-8000-00000000000a', '2026-01-06', 'Lunch with Jane.

The train was late again.', 6, 2, 'spoken', 1798048569188, 0, 'srv', '2026-12-23 17:56:09.188+00', 5, 1798048569186, 1798048569188, '1798048569188:0:srv', '1798048569188:0:srv', '1798048569188:0:srv', '1798048569188:0:srv', 5, false);
INSERT INTO public.journal_page (user_id, day, body, mood, energy, source, stamp_ms, stamp_counter, stamp_actor, updated_at, seq, rc, ru, mood_stamp, energy_stamp, source_stamp, document_stamp_stamp, body_rev, body_merged) VALUES ('00000000-0000-4000-8000-00000000000a', '2026-01-07', '', NULL, NULL, 'typed', 1798048569191, 6, 'johndoephone', '2026-12-23 17:56:09.192+00', 7, 1798048569190, 1798048569192, '1798048569192:0:srv', '1798048569192:0:srv', '1798048569192:0:srv', '1798048569192:0:srv', 7, false);
INSERT INTO public.journal_page (user_id, day, body, mood, energy, source, stamp_ms, stamp_counter, stamp_actor, updated_at, seq, rc, ru, mood_stamp, energy_stamp, source_stamp, document_stamp_stamp, body_rev, body_merged) VALUES ('00000000-0000-4000-8000-00000000000a', '2024-02-29', '  “Naïve” café — 東京 👩‍👩‍👧
	a tab, a quote " and a slash \ 

', 0, 10, 'typed', 1798048569193, 7, 'johndoephone', '2026-12-23 17:56:09.194+00', 8, 1798048569194, 1798048569194, '1798048569194:0:srv', '1798048569194:0:srv', '1798048569194:0:srv', '1798048569194:0:srv', 8, false);
INSERT INTO public.journal_page (user_id, day, body, mood, energy, source, stamp_ms, stamp_counter, stamp_actor, updated_at, seq, rc, ru, mood_stamp, energy_stamp, source_stamp, document_stamp_stamp, body_rev, body_merged) VALUES ('00000000-0000-4000-8000-00000000000b', '2026-01-05', 'Lunch with John.', 8, NULL, 'typed', 1798048569196, 0, 'janedoephone', '2026-12-23 17:56:09.196+00', 1, 1798048569196, 1798048569196, '1798048569196:0:srv', '1798048569196:0:srv', '1798048569196:0:srv', '1798048569196:0:srv', 1, false);
INSERT INTO public.journal_page (user_id, day, body, mood, energy, source, stamp_ms, stamp_counter, stamp_actor, updated_at, seq, rc, ru, mood_stamp, energy_stamp, source_stamp, document_stamp_stamp, body_rev, body_merged) VALUES ('00000000-0000-4000-8000-00000000000c', '2026-01-05', 'Nobody asked me about Echoes.', NULL, NULL, 'typed', 1798048569197, 0, 'nonamephone', '2026-12-23 17:56:09.198+00', 1, 1798048569198, 1798048569198, '1798048569198:0:srv', '1798048569198:0:srv', '1798048569198:0:srv', '1798048569198:0:srv', 1, false);


--
-- Data for Name: journal_sync_state; Type: TABLE DATA; Schema: public; Owner: -
--

INSERT INTO public.journal_sync_state (user_id, placeholder, placeholder_stamp, privacy_line, privacy_line_stamp, first_page, first_page_stamp, scales, scales_stamp, seq, rc, ru) VALUES ('00000000-0000-4000-8000-00000000000a', 'retired', '1798048569174:0:r_johndoephone', 'pending', NULL, 'retired', '1798048569174:0:r_johndoephone', 'pending', NULL, 1, 1798048569174, 1798048569174);


--
-- Data for Name: sync_scopes; Type: TABLE DATA; Schema: public; Owner: -
--

INSERT INTO public.sync_scopes (key, kind, owner, governed_by, state, seq, counters, digest, open, dead_at, created_at) VALUES ('acct:00000000-0000-4000-8000-00000000000a/journal', 'product', '00000000-0000-4000-8000-00000000000a', NULL, 'alive', 8, '{}', '\x19f233c8b033ebf706a9759c3dff899e89c311855b689b1bbad54d486364a591', false, NULL, '2026-12-23 17:56:09.175226+00');
INSERT INTO public.sync_scopes (key, kind, owner, governed_by, state, seq, counters, digest, open, dead_at, created_at) VALUES ('acct:00000000-0000-4000-8000-00000000000b/journal', 'product', '00000000-0000-4000-8000-00000000000b', NULL, 'alive', 1, '{}', '\x2cf4653a80a395f96e42d3ac4c866ab197047c973b215bebbed4ac22fd199712', false, NULL, '2026-12-23 17:56:09.196681+00');
INSERT INTO public.sync_scopes (key, kind, owner, governed_by, state, seq, counters, digest, open, dead_at, created_at) VALUES ('acct:00000000-0000-4000-8000-00000000000c/journal', 'product', '00000000-0000-4000-8000-00000000000c', NULL, 'alive', 1, '{}', '\x795bc7bbc431757a6ac2df8fa9eab22e830d0c4a657f7c8388e6151531607d05', false, NULL, '2026-12-23 17:56:09.198392+00');


--
-- PostgreSQL database dump complete
--


