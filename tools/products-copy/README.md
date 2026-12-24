# The copy of roadmap's, gym's and journal's data

On the day of the switch ([roadmap-service.md](../../docs/foundation/roadmap-service.md) §11) the data of the three products
moves out of the C++ server's database into their services', once. Each service has the program that copies its product,
`services/<product>/tools/copy`, and its specification says in §9 what that program proves. This folder runs the three as
one, all of them or none, and goes with them once the switch is checked.

| File | Does |
|---|---|
| [ops-roadmap-copy.yml](../../.github/workflows/ops-roadmap-copy.yml) | **Ops · roadmap copy**, started by hand from `main` or `rust-services`: builds the images, runs the script on the host, seals what comes back. |
| `copy-products.sh` | The run on the host. |
| `old_server/pull.py` | Asks a C++ server for a product's scope of each account, as gym's and journal's programs read it. |
| `old_server/doors.py` | That server's doors as a client meets them, for the programs' `fixture/generate.py` alone. |

## A run

1. It refuses from any other branch, and beside a deploy: it takes the deploys' lock on GitHub, and the
   [host's lock](../../backend/deploy/README.md#the-hosts-lock) on the host. The copy that counts also refuses without its
   confirmation, and unless *Deploy to VPS* is disabled.
2. It builds the three services' images from the commit it was started from, and sends them to the host with the script.
   The host needs none of the new services.
3. On the host it refuses when gym's or journal's database is there already, and when memory or disk is short.
4. **The copy that counts stops the C++ server** and roadmap's service. A rehearsal stops nothing.
5. It restores the tables the copies read, as they are at one instant, into a Postgres of its own: in memory, on a network
   with no way out.
6. It makes three new databases, `windmill_roadmap_copy` and so on, each owned by its service's role. In a rehearsal they
   stand in the run's own Postgres, in the copy that counts in production's.
7. Roadmap's program copies from the restore. Then a C++ server starts over it, from the image production's own runs, and
   gym's and journal's programs each copy from what that server answers. Each program makes its database the service's
   store, copies, proves what it wrote and commits. One that stops does not stop the next, so a run names all it can.
8. When all three passed, one transaction gives the three databases their names. `windmill_roadmap` from before, which
   nobody has used, becomes `windmill_roadmap_unused` in it. When one stopped, all three are dropped, and what step 4
   stopped starts again. When the transaction's answer is lost, the run asks the database what stands before it says either.

On the host a rehearsal differs from the copy that counts in steps 4 and 6 alone.

**What stays.** Nothing of a run stays on the host: not the restore, the reports, the images or the containers, also when its
connection is lost or it is stopped. The rows are never on the disk but in the new databases, and what the C++ server
answers is in no file. Killed outright (`kill -9`), a run leaves what it had made: its containers end by themselves within
the hour, its reports are in `/dev/shm`, and the next run removes it all, the databases of a copy that counts when the next
one counts too. What step 4 stopped stays down until then. The roles `windmill_roadmap`, `windmill_gym` and
`windmill_journal` stay in production's Postgres; the deploy gives the two new ones their login.

**What it takes.** By M, what the tables read take in production with their indexes, in MiB. A rehearsal and the copy that
counts ask for the same, so a rehearsal that fitted says the other will:

| | Its limit | Seen at M = 43 |
|---|---|---|
| The run's Postgres, the restore and a rehearsal's databases in it | 288 + 4 M | 304 |
| The C++ server | 256 | 138 |
| One pull | 64 | 31 |
| One copy | 64 + 6 M | 257 |
| **All of them** | **672 + 10 M** | **under 600 at one moment** |

The run refuses unless the host has 256 MiB more than that available. Each container is held to its limit without swap,
and is the kernel's first choice to kill, before any live service. The host was last seen with 2.4 GB available with the AI
service idle, so M may be about 145; with 1.1 GB, which that service leaves at its own limit, 17. The run at M = 43 took half
a minute on a Mac.

## Rehearse

Any day, as often as wanted:

```sh
gh workflow run ops-roadmap-copy.yml --ref rust-services -f rehearse=true
gh run watch "$(gh run list --workflow ops-roadmap-copy.yml --limit 1 --json databaseId --jq '.[0].databaseId')"
```

The log says for each product whether it passed. The rest is in the sealed bundle:
[open it](../../backend/deploy/README.md#open-a-copys-bundle).

## The day of the switch

1. Every device has synced, and the last rehearsal passed.
2. A backup, seen green: `gh workflow run gym-backup.yml`. The copy and the release both change the one Postgres, and
   nothing backs it up by itself.
3. The copy that counts, with *Deploy to VPS* disabled first. A build of `main` begun before the copy starts that workflow
   when it ends, and it would start the C++ server beside the copies kept:

   ```sh
   gh workflow disable deploy.yml
   gh workflow run ops-roadmap-copy.yml --ref rust-services -f rehearse=false -f confirm='move roadmap, gym and journal'
   ```

   From here the site is down.
4. When it has ended, look in its log for the sentence **All three copies are kept**, not at its colour:
   - **It is there.** The copies count, and the site stays down until the release. The run is red all the same when it
     could not clean up after itself, and says what it left. Read the three reports beside the last rehearsal's. A run that
     refuses because production holds the services' databases already says the same of the one before it.
   - **It says that a copy stopped, or why else the run refused.** Production is as it was: the log names what it started
     again, and the bundle says why. Then `gh workflow enable deploy.yml`, and dispatch *Deploy to VPS* for what `main`
     built meanwhile, since a workflow makes up for no run it missed while disabled.
   - **It says that the run was killed, that its connection was lost, or that Postgres did not say whether the three names
     were taken.** The site may be down, and *Deploy to VPS* stays disabled. Once Postgres answers, start the same again: it
     refuses when production holds the services' databases, which means all three copies are kept. If not, it copies anew,
     and starts the site again should a copy stop.
5. The release: enable the deploy right before the merge, with no build of `main` still running, and merge `rust-services`,
   its migrations as the copy was made with. Merge nothing else since step 3. The deploy gives each role its password and
   starts the services on what was copied.

   ```sh
   gh run list --workflow backend.yml --branch main --limit 1
   gh workflow enable deploy.yml
   ```

**To take a copy back before the merge**, on the host in `~/windmill`, then `gh workflow enable deploy.yml` as after a copy
that stopped. The next one starts from step 2:

```sh
for name in roadmap gym journal; do
  docker compose exec -T db psql -U windmill -d postgres -c "drop database windmill_$name"
done
docker compose exec -T db psql -U windmill -d postgres -c 'alter database windmill_roadmap_unused rename to windmill_roadmap'
docker start windmill-server-1 windmill-roadmap-1
```

**After the merge** there is no way back. `windmill_roadmap_unused` goes with the old tables, once the copy has been checked.

## The reports

`roadmap.json`, `gym.json` and `journal.json` name scopes, types, ids and rules, never a word, a name, a weight or a rating.
- `outcome` is `committed` or `stopped`. Committed is said of the program's own new database: `run.log` says whether all
  three were kept.
- A stopped one names the step and the error; findings are listed by record and rule, the first 100 of them.
- **A pull that fails** is told as the copy that stopped. The pull's own reason is in `run.log` alone.
- **Counts and digests** stand by scope. Where nothing was written between two runs, they are the same in both.
- `links` in gym's counts the share links to workouts and to the log, the ended and expired ones too, and the workouts that
  snapshots froze. No report holds a link's token, which opens the log to whoever has it: a finding names the link's id.
- `unstamped` in gym's counts the values the engine never stamped, by table and column. No pull shows one, so the copy
  leaves it behind. A column with a default counts here harmlessly, and so does one whose value is in another table; a
  count that surprises is worth a look at that column in the old tables.

## When a run's connection is lost

`ssh` ended 255, or the job was cancelled. The run goes on to its end on the host, and the copy that counts may still count.
Its bundle is lost. Start the same again: it refuses while the lost run holds the host's lock. After that a copy that counts
refuses if gym's and journal's databases are there, which means all three copies are kept.

**A run killed outright**, or with the host going down under it, leaves the site down, and mostly with none of the three
kept. The next copy that counts starts the site again should it stop. To have the site back without one, when production
holds no `windmill_gym`: `docker start windmill-server-1 windmill-roadmap-1` on the host.
