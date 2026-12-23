-- What Echoes keeps of a journal. The pages themselves, their ratings and their older versions are the engine's.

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
  unanswered     integer not null,
  version        bigint not null,
  primary key (account, day),
  check (num_nulls(cut_body_hash, cut_segment, cut_embed) in (0, 3)),
  check (num_nulls(derived_segment, derived_embed, derived_judge) in (0, 3))
);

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
