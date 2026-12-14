-- The probe's own tables, which the engine never reads, each keyed by the scope that wrote it.

create table probe.receipts (
  scope    text collate "C" not null,
  called   text collate "C" not null,
  resolved text not null,
  primary key (scope, called)
);

create table probe.copies (
  scope text collate "C" not null,
  dst   text collate "C" not null,
  src   text not null,
  primary key (scope, dst)
);

create table probe.branches (
  scope  text collate "C" not null,
  child  text collate "C" not null,
  parent text not null,
  title  text not null,
  primary key (scope, child)
);
