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

1. It refuses from any other branch, without the confirmation when it counts, and beside a deploy: it takes the deploys' lock
   on GitHub, and the [host's lock](../../backend/deploy/README.md#the-hosts-lock) on the host.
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

A rehearsal differs from the copy that counts in steps 4 and 6 alone.

**What stays.** Nothing of a run stays on the host: not the restore, the reports, the images or the containers, also when its
connection is lost or it is stopped. The rows are never on the disk but in the new databases, and what the C++ server
answers is in no file. Killed outright (`kill -9`), a run leaves what it had made: its containers end by themselves within
the hour, its reports are in `/dev/shm`, and the next run removes it all, the databases of a copy that counts when the next
one counts too. The roles `windmill_roadmap`, `windmill_gym` and `windmill_journal` stay in production's Postgres; the deploy
gives the two new ones their login.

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
2. The copy that counts:

   ```sh
   gh workflow run ops-roadmap-copy.yml --ref rust-services -f rehearse=false -f confirm='move roadmap, gym and journal'
   ```

   From here the site is down. When the run ends red, production is as it was, the C++ server runs again, and the bundle
   says why. One red end differs: Postgres did not say whether the three names were taken, and the site stays down. Once
   Postgres answers, start the same again: it refuses when they are, which means the copy is kept, and copies anew when they
   are not. Should that one stop, start the C++ server by hand, as [below](#when-a-runs-connection-is-lost).
3. When it ends green, read the three reports beside the last rehearsal's, then merge `rust-services`, its migrations as the
   copy was made with. Merge and deploy nothing else in between: `main`'s deploy would start the C++ server again. The
   deploy gives each role its password and starts the services on what was copied.

**To take a copy back before the merge**, on the host in `~/windmill`, then start again from step 2:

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
- **Counts and digests** stand by scope. Where nothing was written between two runs, they are the same in both.
- `links` in gym's counts the share links to workouts and to the log, the ended and expired ones too, and the workouts that
  snapshots froze. No report holds a link's token, which opens the log to whoever has it: a finding names the link's id.
- `unstamped` in gym's counts the values the engine never stamped, by table and column. No pull shows one, so the copy
  leaves it behind. A column with a default counts here harmlessly, and so does one whose value is in another table; a
  count that surprises is worth a look at that column in the old tables.

## When a run's connection is lost

`ssh` ended 255, or the job was cancelled. The run goes on to its end on the host, and the copy that counts may still count.
Its bundle is lost. Start the same again: it refuses while the lost run holds the host's lock. After that a copy that counts
refuses if gym's and journal's databases are there, which means all three copies are kept. If the host itself went down
meanwhile, what the run stopped may still be down, with none of the three kept: `docker start windmill-server-1
windmill-roadmap-1`.
