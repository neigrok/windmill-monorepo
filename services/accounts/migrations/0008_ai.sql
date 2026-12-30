-- An answer about an AI service, an installation and what its network has used are saved over the version they were loaded at.
alter table ai_consent add column version bigint not null default 1;
alter table ai_installations add column version bigint not null default 1;
alter table ai_installation_network_limits add column version bigint not null default 1;
