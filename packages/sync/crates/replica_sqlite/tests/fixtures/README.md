# A store as an earlier build wrote it

`earlier_sqlite.db` is a whole store (layout 1) of three cards of the probe product, the second with a title of 12,000
bytes, so that it spills over several pages. Every word in it is made up.
`port::tests::a_store_that_an_earlier_sqlite_wrote_is_read_and_written_on` opens it, reads it, writes on and has SQLite
check the whole file.

**Written on 2026-12-29** by this crate at commit `f93efca6c`, on a Mac, with the bundled SQLite 3.55.0
(`libsqlite3-sys` 0.41.0). Of SQLite's parts only `SQLITE_OMIT_LOAD_EXTENSION` was left out then; its JSON, its dates and
three more were still in it. That commit's `sqlite.toml` has every flag.

**How:** `StoreFile::open_writer`, one `StorePort::apply` of the three cards as the test spells them, `commit`, and
`PRAGMA wal_checkpoint(TRUNCATE)`, so that the one file holds everything. No log lies beside it: a store whose log was
left behind is not what this file shows.

**A change of SQLite's version or flags leaves the file as it is.** The test then says whether the new build still reads
what people's phones hold. The other way round, whether the build before reads what the new one writes, is asked by hand:
write the same three cards with the new build and let the old one run the test over them. On 2026-12-29 both held, and the
two builds wrote the same bytes.

A new layout of the store refuses this file. Then write one of that layout in the same way, and say here which build did.
