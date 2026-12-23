# What a gym receipt remembers

A command or a set may be sent again after its answer was lost. Its receipt keeps a sha256 of what was first asked, and
a repeat must ask the same. The C++ server made those hashes in four ways, and a repeat may arrive after gym has left
it, so `digests.json` records them: requests, each with the hash C++ gave it. The file stands alone: nothing that reads
it needs the C++ server.

| `kind` | What is hashed | C++ |
|---|---|---|
| `canonical` | the request's canonical JSON (JCS) | `sha256(jcs(request))` |
| `set` | the set and its workout, `session`: no number, the load to the cent, an absent note empty | `gymSetRequestHash` |
| `import` | the workout's own members and each set's hash | `gymImportRequestHash` |
| `correction` | the request without its workout's id | `gymCorrectionRequestHash` |

All but `canonical` hash jsoncpp's own text: members in the order of their bytes, text escaped to ASCII, and a real
number told from a whole one, so a load of 80 kg is `80.0`.

**A set with an RPE.** Sets carried an RPE once, and their receipts hashed it in. No request can name it now, so such a
receipt holds the set that one of the RPEs from 1.0 to 10.0 completes (`gymSetReceiptHolds`). `repeats` lists requests
sent again under the case's hash, and `holds` is C++'s answer to each.

## Running it again

While `backend/` is in the repository, `./generate.sh` compiles `generate.cpp` with the C++ server's own headers and
writes every `hash` and `holds` again from the requests. It needs a C++20 compiler and jsoncpp, whose folder is
`$JSONCPP` (Homebrew's by default). To add a case, write its `name`, `kind` and `request` into `digests.json` and run
it. Once the C++ server is deleted, `generate.cpp` and `generate.sh` go with it, and the recorded file stays.
