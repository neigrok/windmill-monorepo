-- What Echoes keeps of a journal. The pages themselves, their ratings and their older versions are the engine's.

-- One row an account: what the person answered about Echoes, and what was spent on their journal.
create table journal.echo_accounts (
  account     text collate "C" primary key,
  is_on       boolean,
  answered_at bigint,
  held_until  bigint not null,
  served_at   bigint not null,
  -- When a call paid for from it was last answered.
  paid_at     bigint not null,
  judged_at   bigint[] not null,
  -- Pages of a backlog cut in that month.
  cuts_month  bigint not null,
  cuts        integer not null,
  version     bigint not null,
  check (num_nulls(is_on, answered_at) in (0, 2)),
  check (array_position(judged_at, null) is null)
);

-- One row a page. One left without writing keeps its row and nothing of its words.
create table journal.echo_pages (
  account        text collate "C" not null,
  day            text collate "C" not null,
  has_writing    boolean not null,
  source         text not null check (source in ('typed', 'spoken')),
  body_hash      bytea not null,
  saved_at       bigint not null,
  -- What its passages were cut from.
  cut_body_hash  bytea,
  cut_segment    text,
  cut_embed      text,
  -- What is owed for it. A claimed page is ready again when its claim ends.
  state          text not null check (state in ('due', 'claimed', 'derived', 'declined', 'resting')),
  ready_at       bigint,
  cause          text check (cause in ('saved', 'match_changed', 'history_changed', 'version_moved')),
  opened_bytes   bigint,
  work           text check (work in ('derive', 'cut_alone', 'place_alone')),
  -- What it settled or came to rest under.
  derived_segment text,
  derived_embed   text,
  derived_judge   text,
  judged_at      bigint[] not null,
  attempts       integer not null,
  -- Calls without an answer since its last save, and since when it waits for one, through saves too.
  unanswered     integer not null,
  unanswered_since bigint,
  version        bigint not null,
  primary key (account, day),
  check (octet_length(body_hash) = 32 and coalesce(octet_length(cut_body_hash), 32) = 32),
  check (num_nulls(cut_body_hash, cut_segment, cut_embed) in (0, 3)),
  -- A page owed has a time and a cause, one claimed what for as well, and one owed nothing none of them.
  check (
    case state
      when 'due' then num_nulls(ready_at, cause) = 0 and work is null
      when 'claimed' then num_nulls(ready_at, cause, work) = 0
      else num_nonnulls(ready_at, cause, work) = 0
    end
    and (opened_bytes is not null) = (cause is not distinct from 'saved')
    and (unanswered_since is null or ready_at is not null)),
  check (num_nulls(derived_segment, derived_embed, derived_judge) in (0, 3)),
  check (array_position(judged_at, null) is null)
);
-- What the worker asks for every few seconds.
create index echo_pages_owed on journal.echo_pages (account, ready_at) where ready_at is not null;
create index echo_pages_claimed on journal.echo_pages (account, day) where state = 'claimed';

-- One row a passage: the page's own words, the byte of the page they begin at, and the vector that places them.
-- The words are UTF-8 bytes, since a text column refuses U+0000.
create table journal.spans (
  account text collate "C" not null,
  id      bigint generated always as identity,
  day     text collate "C" not null,
  start   bigint not null,
  words   bytea not null,
  vector  bytea not null,
  embed   text not null,
  primary key (account, id),
  foreign key (account, day) references journal.echo_pages on delete cascade
);
create index spans_by_day on journal.spans (account, day, start);

-- One row an echo: a passage, and the one of an earlier page that it echoes. It goes when either goes.
create table journal.echoes (
  account      text collate "C" not null,
  trigger_span bigint not null,
  match_span   bigint not null,
  cosine       real not null,
  relation     real not null,
  is_own_voice boolean not null,
  curator      text not null,
  primary key (account, trigger_span, match_span),
  foreign key (account, trigger_span) references journal.spans on delete cascade,
  foreign key (account, match_span) references journal.spans on delete cascade
);
create index echoes_by_match on journal.echoes (account, match_span);

-- One row two texts that the reader waved apart. A page cut again finds it by the hashes of what its passages say.
-- It goes when either page is deleted: a few words can be guessed from their hash.
create table journal.echo_dismissals (
  account      text collate "C" not null,
  trigger_hash bytea not null,
  match_hash   bytea not null,
  day          text collate "C" not null,
  match_day    text collate "C" not null,
  primary key (account, trigger_hash, match_hash, day, match_day),
  foreign key (account, day) references journal.echo_pages on delete cascade,
  foreign key (account, match_day) references journal.echo_pages on delete cascade,
  check (octet_length(trigger_hash) = 32 and octet_length(match_hash) = 32)
);

-- One row a thing the reader did with an echo, beside what the echo was worth then. It goes when either passage goes.
create table journal.echo_signals (
  account      text collate "C" not null,
  trigger_span bigint not null,
  match_span   bigint not null,
  reaction     text not null check (reaction in ('opened', 'useful', 'not_useful')),
  cosine       real not null,
  relation     real not null,
  curator      text not null,
  primary key (account, trigger_span, match_span, reaction),
  foreign key (account, trigger_span) references journal.spans on delete cascade,
  foreign key (account, match_span) references journal.spans on delete cascade
);
create index echo_signals_by_match on journal.echo_signals (account, match_span);
