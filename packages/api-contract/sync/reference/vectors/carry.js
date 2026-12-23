// carry.json (§7.13, A.3): a phone or a browser moves journal out of the store it shared with gym, for the web and the
// iPhone to replay. Each case is played once against the reference servers, which gives the answers its steps carry.

import { Device, Replica } from "../client/replica.js";
import { DAY, Scenario } from "./carry-scenario.js";

const OTHER_DAY = "2026-10-02";
const OLDER = { build: "older" };
const ADD = { decisions: { journal: "add" } };
const TOO_LONG = 131_072;

// A device the older build used, up to the start of the version 17 build.
const signedOut = () => new Scenario();
const signedIn = (...pages) => {
  const phone = new Scenario();
  for (const [body, extra] of pages) phone.elsewhere(body, extra);
  return phone.signIn("shared", OLDER).sync("shared", OLDER);
};

// What the version 17 build does once online: its store pulls, settles and sends until nothing is left.
const arrives = (phone) => phone.sync("own").read();

const theCarry = () => [
  ["signed out: the pages and their claims go to journal's store, and the sign-in there asks Add", () => {
    const phone = signedOut().elsewhere("Written elsewhere").write("Morning walk", OLDER).write("Slept late", { ...OLDER, day: OTHER_DAY }).begin().switched();
    phone.carry().read();
    phone.signIn("shared").signIn("own", ADD);
    return arrives(phone);
  }],
  ["signed out: Discard at the sign-in lets go of the carried pages", () => {
    const phone = signedOut().elsewhere("Written elsewhere", { day: OTHER_DAY }).write("Morning walk", OLDER).begin().switched().carry();
    phone.signIn("own", { decisions: { journal: "discard" } });
    return arrives(phone);
  }],
  ["signed in: the confirmed pages are drawn from journal's store before anything is pulled", () => {
    const phone = signedIn(["Morning walk", { mood: 7 }], ["Slept late", { day: OTHER_DAY }]).begin().switched();
    phone.carry().read();
    return arrives(phone);
  }],
  ["dormant: an account's unsent page waits through the carry for its sign-in, and nobody signed out sees it", () => {
    const phone = signedIn(["Morning walk"]).write("Morning walk then tea", OLDER).signOut("shared", "keep", OLDER).begin().switched();
    phone.carry().read();
    phone.signIn("own");
    phone.read();
    return arrives(phone);
  }],
  ["dormant: an account no other product uses here leaves the shared store with journal", () => {
    const phone = signedIn(["Morning walk"]).write("Evening tea", { ...OLDER, day: OTHER_DAY }).signOut("shared", "keep", OLDER).write("Signed out words", OLDER).begin();
    return phone.carry();
  }],
  ["offline: the carry needs no network, and the pages take writing before the first pull", () => {
    const phone = signedIn(["Morning walk"]).write("Morning walk then tea", OLDER).begin();
    phone.carry().read();
    phone.write("Morning walk then tea and toast").write("Slept late", { day: OTHER_DAY });
    phone.restart().read();
    return arrives(phone.switched());
  }],
  ["cut short after the copy: the room stays in the shared store, and the next run copies anew what was written meanwhile", () => {
    const phone = signedIn(["Morning walk"]).write("Morning walk then tea", OLDER).begin().switched();
    phone.carry(1).restart().read();
    phone.write("Morning walk then tea and toast");
    phone.push("own");
    phone.restart().carry().read();
    return arrives(phone);
  }],
  ["cut short after letting go: the pages are in journal's store, and the next run only writes its record", () => {
    const phone = signedIn(["Morning walk"]).write("Morning walk then tea", OLDER).begin().switched();
    phone.carry(2).restart().read();
    phone.carry().read();
    return arrives(phone);
  }],
  ["failed: journal stays where it was, silent, while gym goes on, and the next start tries again", () => {
    const phone = signedIn(["Morning walk"]).write("Morning walk then tea", OLDER).weighIn(80, OLDER).begin().switched();
    phone.carry(0).read();
    phone.write("Morning walk then tea and toast");
    phone.push("own");
    phone.sync("shared").read();
    phone.restart().carry().read();
    return arrives(phone);
  }],
  ["failed: the old server's answers it took meanwhile do not count at journal's service", () => {
    const phone = signedIn(["Morning walk"]).write("Morning walk then tea", OLDER).begin().switched();
    phone.carry(0).weighIn(80);
    phone.sync("shared");
    phone.restart().carry();
    return arrives(phone);
  }],
  ["letting go gives back the number of a sent save, and the weigh-in sent after it is numbered again", () => {
    const phone = signedIn(["Morning walk"]).write("Morning walk then tea", OLDER).weighIn(80, OLDER);
    phone.push("shared", { ...OLDER, isLost: true });
    phone.begin().switched().carry();
    return phone.sync("shared");
  }],
  ["the device rows of no page go across as they stand, and the shared store keeps none", () => {
    const phone = signedIn(["Morning walk"]);
    Object.assign(phone.stores.shared.activeReplica.deviceRows("journal"), {
      "carry:0123456789abcdef": { "2026-10-01": "0123456789abcdef" },
      talkTake: { day: DAY, bytesBefore: 12, pageDigest: "0123456789abcdef", sessions: [{ callId: "aaaaaaaaaaaaaaaaaaaaaa", bytesSaved: 0, heardAt: 1760000000000 }] },
    });
    return phone.begin().carry().read();
  }],
  ["a draft of the day goes across beside its unsent page, and is drawn until the day is written", () => {
    const phone = signedIn(["Morning walk"]).write("Morning walk then tea", OLDER).draft("Morning walk then a draft", { ...OLDER, typedOver: null }).begin().switched();
    phone.carry().read();
    arrives(phone);
    return arrives(phone.write("Morning walk, tea and toast"));
  }],
  ["a draft alone goes across, and the day takes writing beside it", () => {
    const phone = signedIn(["Morning walk"]).draft("A draft of the day after", { ...OLDER, day: OTHER_DAY }).begin().switched();
    phone.carry().read();
    phone.write("Morning walk then tea");
    return arrives(phone);
  }],
  ["a sign-out asks about an unsent page and a draft as about any unsent work", () => {
    const phone = signedIn(["Morning walk"]).write("Morning walk then tea", OLDER).draft("A draft of the day after", { ...OLDER, day: OTHER_DAY }).begin();
    return phone.carry().signOut("own");
  }],
  ["an entry that also retires an invitation keeps that part, and it is sent", () => {
    const phone = signedIn(["Morning walk"]).write("Morning walk then tea", { ...OLDER, retirements: { scales: "retired" } }).begin().switched();
    return arrives(phone.carry());
  }],
];

const laterRuns = () => {
  // The older build put back over a carried store, which writes into the shared one again.
  const carried = () => arrives(signedIn(["Morning walk"]).begin().carry());
  return [
    ["a second run: an older build's late save joins the page journal's store holds", () => {
      const phone = carried().restart();
      phone.sync("shared", OLDER);
      phone.write("Morning walk late words", OLDER).begin();
      phone.restart().carry().read();
      return arrives(phone.switched());
    }],
    ["a second run: the day's unsent page first takes in what journal's store still has unsent", () => {
      const phone = carried().switched().sync("own").write("Morning walk evening tea").begin();
      phone.restart().write("Late words", OLDER).restart();
      phone.carry().read();
      return arrives(phone);
    }],
    ["a second run cut short after it added: the next one takes nothing twice", () => {
      const phone = carried().restart().write("Late words", OLDER).write("Late too", { ...OLDER, day: OTHER_DAY }).begin();
      phone.restart().carry(1).restart().carry().read();
      return arrives(phone.switched());
    }],
    ["a second run cut short after it added, and the older build then shortened what it took: the shorter text stands", () => {
      const phone = carried().restart().write("Morning walk late words", OLDER).begin();
      phone.restart().carry(1).restart().write("Morning walk late", OLDER);
      phone.restart().carry().read();
      return arrives(phone.switched());
    }],
    ["a second run: what the older build pulled since is drawn before anything is pulled", () => {
      const phone = carried().restart().elsewhere("Written elsewhere");
      phone.sync("shared", OLDER).begin();
      return phone.restart().carry().read();
    }],
    ["a second run: a late save the old server admitted, its answer lost, is known for its own", () => {
      const phone = carried().write("Morning walk evening tea").restart();
      phone.sync("shared", OLDER).write("Late words", OLDER);
      phone.push("shared", { ...OLDER, isLost: true });
      phone.begin().restart().carry().read();
      return arrives(phone.switched());
    }],
    ["a second run: a late page written over another device's, before a sign-out with Keep, is known by the text it was written over", () => {
      const phone = carried().write("Evening tea").signOut("own", "keep").restart().elsewhere("Written elsewhere");
      phone.sync("shared", OLDER).write("Written elsewhere late", OLDER).signOut("shared", "keep", OLDER).begin();
      phone.restart().carry().switched().signIn("own");
      return arrives(phone);
    }],
    ["a second run: the page of two writings has the stamp of the later, so a page cleared between them up to version 16 does not clear it", () => {
      const phone = carried().restart();
      phone.sync("shared", OLDER).write("Late words", OLDER).elsewhere("").switched();
      phone.begin().restart().write("Evening tea").carry().read();
      return arrives(phone);
    }],
    ["a second run: signed-out pages an older build left beside a signed-in seat ask Add or Discard at the next sign-in", () => {
      const phone = carried().restart().signOut("shared", "keep", OLDER).write("Late words", OLDER).begin().switched();
      phone.restart().carry().read();
      phone.signIn("own", ADD).read();
      return arrives(phone);
    }],
    ["a second run: the draft here stays current and the late one is kept apart, as the take heard later and the higher clock go on", () => {
      const phone = carried().draft("A draft here");
      const take = { day: DAY, bytesBefore: 12, pageDigest: "0123456789abcdef", sessions: [{ callId: "aaaaaaaaaaaaaaaaaaaaaa", bytesSaved: 0, heardAt: 1760000000000 }] };
      const later = { ...take, sessions: [{ callId: "bbbbbbbbbbbbbbbbbbbbbb", bytesSaved: 0, heardAt: 1760000060000 }] };
      Object.assign(phone.stores.own.activeReplica.deviceRows("journal"), { talkTake: take, contentClock: { ms: 1760000000000, counter: 1 } });
      phone.restart().draft("A late draft", OLDER);
      Object.assign(phone.stores.shared.activeReplica.deviceRows("journal"), { talkTake: later, contentClock: { ms: 1760000000000, counter: 2 } });
      return phone.begin().restart().carry().read();
    }],
    ["a second run, and one cut short before it: a late claim of a signed-out day goes on beside the claim that waits in journal's store", () => {
      const phone = signedOut().write("Morning walk", OLDER).begin().carry().restart();
      phone.write("Late words", OLDER).write("Late too", { ...OLDER, day: OTHER_DAY });
      phone.restart().carry(1).restart().carry().read();
      phone.write("Late too, and later", { day: OTHER_DAY }).switched().signIn("own", ADD);
      return arrives(phone);
    }],
    ["a second run: a claim journal's store took before a sign-in goes on there, and no second time signed out", () => {
      const phone = signedOut().carry().restart().write("Morning walk", OLDER).begin();
      phone.restart().carry(1).signIn("own", ADD);
      phone.write("Morning walk then tea").signOut("own", "keep").restart().carry().read();
      phone.switched().signIn("own");
      return arrives(phone);
    }],
    ["a second run: a claim an account took in an older build since is that account's here too, and nobody signed out reads what it wrote in it", () => {
      const phone = signedOut().carry().restart().write("Morning walk", OLDER).restart().carry(1).restart();
      phone.signIn("shared", { ...OLDER, ...ADD }).write("Morning walk then tea", OLDER).begin().switched();
      phone.restart().carry().read();
      phone.signIn("own");
      return arrives(phone);
    }],
    ["a second run: a claim an account took in an older build since, and that the old server answered, is that account's here too", () => {
      const phone = signedOut().carry().restart().write("Morning walk", OLDER).restart().carry(1).restart();
      phone.signIn("shared", { ...OLDER, ...ADD }).write("Morning walk then tea", OLDER);
      phone.push("shared", OLDER);
      phone.pull("shared", OLDER);
      phone.begin().switched().restart().carry().read();
      phone.signIn("own");
      return arrives(phone);
    }],
    ["a second run: a claim the old server answered goes to a store that already met its service, and is asked there again", () => {
      const phone = signedOut().carry().signOut("shared", "keep").signIn("own").switched().sync("own").restart();
      phone.write("Late words", OLDER).signIn("shared", { ...OLDER, ...ADD });
      phone.push("shared", OLDER);
      phone.begin().restart().carry().read();
      return arrives(phone);
    }],
    ["a second run: a claim both stores gave the same account, edited in each: both edits stand", () => {
      const phone = signedOut().carry().restart().write("Morning walk", OLDER).restart().carry(1);
      phone.signIn("own", ADD).write("Morning walk then tea").restart();
      phone.signIn("shared", { ...OLDER, ...ADD }).write("Late words", OLDER);
      phone.begin().restart().carry().read();
      return arrives(phone.switched());
    }],
    ["a second run after the shared store was lost: journal's own record keeps its pages", () => {
      const phone = carried().write("Morning walk evening tea");
      phone.stores.shared = new Device({ active: "rp_000000000000000000000000000000ff", replicas: [Replica.fresh({ replica: "rp_000000000000000000000000000000ff" }).toJSON()] });
      phone.begin().restart().carry().read();
      return arrives(phone.switched());
    }],
    ["a run with nothing left to carry commits nothing", () => carried().restart().begin().carry().read()],
  ];
};

const claims = () => [
  ["a claim in doubt: admitted by the old server, sent again under its id, it writes nothing", () => {
    const phone = signedOut().write("Morning walk", OLDER).signIn("shared", OLDER);
    phone.push("shared", { ...OLDER, isLost: true });
    phone.begin().switched().carry().read();
    return arrives(phone);
  }],
  ["a claim answered by the old server and not yet pulled asks the service again", () => {
    const phone = signedOut().write("Morning walk", OLDER).signIn("shared", OLDER).write("Morning walk then tea", OLDER);
    phone.push("shared", OLDER);
    phone.begin().switched().carry().read();
    return arrives(phone);
  }],
  ["a claim the old server answered waits for its service's own answer, though a second run brings the page the older build pulled of it", () => {
    const phone = signedOut().write("Morning walk", OLDER).signIn("shared", OLDER);
    phone.push("shared", OLDER);
    phone.write("Morning walk then tea", OLDER).restart().carry().restart().sync("shared", OLDER).begin();
    phone.restart().carry().step({ op: "settle", store: "own" });
    phone.switched().push("own");
    return arrives(phone);
  }],
  ["two claims of a day: the first settles with what was edited in it, and then the second is sent", () => {
    const phone = signedOut().carry().write("First claim").begin().switched();
    phone.signIn("own", ADD).write("First claim edited");
    phone.signOut("own", "keep").write("Second claim").signIn("own", ADD);
    return arrives(phone);
  }],
  ["three claims of a day, whose ids do not rise: each keeps what was edited in it, and they are sent in the order written", () => {
    const phone = signedOut().carry().begin().write("One", { claimId: "claim_00000033" }).switched();
    phone.signIn("own", ADD).write("One edited").signOut("own", "keep");
    phone.write("Two", { claimId: "claim_00000011" }).signIn("own", ADD).write("One edited\n\nTwo edited").signOut("own", "keep");
    phone.write("Three", { claimId: "claim_00000022" }).signIn("own", ADD);
    return arrives(phone.read());
  }],
  ["the page edited while a claim of its day is on its way: the edit waits for the claim, and both settle in one save", () => {
    const phone = signedIn(["Morning walk"]).begin().carry().switched().sync("own").signOut("own", "keep").write("Evening").signIn("own", ADD);
    phone.pull("own");
    phone.push("own");
    phone.write("Morning walk and tea\n\nEvening").read();
    phone.pull("own");
    return arrives(phone.read());
  }],
  ["an edit across two claims goes to the first it changed, and the other is emptied", () => {
    const phone = signedOut().carry().begin().write("Morning walk").switched().signIn("own", ADD).signOut("own", "keep").write("Evening tea").signIn("own", ADD);
    return arrives(phone.write("Morning walk, evening tea").read());
  }],
  ["a claim with a mood, its page here, its text edited in the older build: the mood it had is not taken for an edit", () => {
    const phone = signedOut().write("Morning walk", { ...OLDER, mood: 7 }).signIn("shared", OLDER);
    phone.push("shared", OLDER);
    phone.pull("shared", OLDER);
    phone.begin().write("Morning walk then tea", { ...OLDER, mood: 7 });
    phone.step({ op: "read", ...OLDER });
    return arrives(phone.switched().carry().read());
  }],
  ["two claims the old server took one after the other, both edited since: each edit takes the place of its own claim's text", () => {
    const phone = signedOut().write("Morning walk", OLDER).signIn("shared", OLDER).signOut("shared", "keep", OLDER);
    phone.write("Evening", OLDER).signIn("shared", { ...OLDER, ...ADD });
    phone.push("shared", OLDER);
    phone.push("shared", OLDER);
    phone.pull("shared", OLDER);
    phone.begin().switched().carry().write("Morning stroll\n\nEvening tea").read();
    return arrives(phone);
  }],
  ["a claim the old server took, edited since, and one written after it: the first is asked again before the second is asked", () => {
    const phone = signedOut().write("Morning walk", OLDER).signIn("shared", OLDER);
    phone.push("shared", OLDER);
    phone.pull("shared", OLDER);
    phone.write("Morning stroll", OLDER).signOut("shared", "keep", OLDER).write("Evening", OLDER);
    phone.begin().switched().carry().signIn("own", ADD).read();
    return arrives(phone);
  }],
  ...[["", (phone) => phone], [", and a sign-out with Keep after it", (phone) => phone.signOut("own", "keep").signIn("own")]].map(([then, goesOn]) =>
    [`the page edited while a claim it holds waits to be asked again${then}: the claim's text stands in it once`, () => {
      const phone = signedOut().elsewhere("Morning walk").write("Evening", OLDER).signIn("shared", { ...OLDER, ...ADD });
      phone.push("shared", OLDER);
      phone.pull("shared", OLDER);
      phone.begin().switched().carry();
      phone.pull("own");
      phone.pull("own");
      return arrives(goesOn(phone.write("Morning walk and tea\n\nEvening")).read());
    }]),
  ["a claim whose mood was taken back in the older build once its page had come: it stays taken back", () => {
    const phone = signedOut().write("Morning walk", { ...OLDER, mood: 7 }).signIn("shared", OLDER);
    phone.push("shared", OLDER);
    phone.pull("shared", OLDER);
    phone.write("Morning walk", OLDER).begin().switched();
    return arrives(phone.carry().read());
  }],
  ["a claim cleared and then written anew without the mood it had: the mood does not come back", () => {
    const phone = signedOut().carry().write("Morning walk", { mood: 7 }).begin().switched().signIn("own", ADD);
    return arrives(phone.write("", { mood: 7 }).write("Evening tea").read());
  }],
  ["a save queued before a sign-out with Keep is an unsent page from the next sign-in on, and joins what was written elsewhere since", () => {
    const phone = signedIn(["Morning walk"]).begin().carry().switched().sync("own").write("Morning walk then tea");
    phone.signOut("own", "keep").elsewhere("Written elsewhere").signIn("own");
    return arrives(phone);
  }],
];

const unsentPages = () => {
  // "Morning" confirmed, and more written offline: what the copy makes a row of.
  const written = (body = "Morning walk then tea", extra = {}) => signedIn(["Morning walk", { mood: 7 }]).write(body, { ...OLDER, mood: 7, ...extra });
  const settles = (phone, elsewhere, extra = {}) => {
    phone.begin().switched();
    if (elsewhere !== undefined) phone.elsewhere(elsewhere, extra);
    phone.carry().read();
    return arrives(phone);
  };
  const unknown = (...bodies) => {
    const phone = signedIn(["Morning walk"]);
    for (const body of bodies) phone.write(body, OLDER);
    return phone;
  };
  return [
    ["unsent page, untouched since: it is saved", () => settles(written())],
    ["unsent page, the service has no page of the day: it is saved", () => settles(signedIn().write("Morning walk", OLDER))],
    ["unsent page, already admitted: nothing is sent, and the row goes", () => {
      const phone = written();
      phone.push("shared", { ...OLDER, isLost: true });
      return settles(phone);
    }],
    ["unsent page, written on another device since: the texts are joined, the account's first", () => settles(written(), "Written elsewhere", { mood: 3, energy: 5 })],
    ["unsent page, held whole by the service's page: that text stands, and the row's scales settle", () => settles(written("Tea"), "Coffee and\nTea at noon", { mood: 3, energy: 5 })],
    ["unsent page, held there but for a trailing newline: that text stands", () => settles(written("Tea at\n"), "Tea at noon", { mood: 7 })],
    ["unsent page, held there only inside a longer word: the texts are joined", () => settles(written("no"), "I know")],
    ["unsent page, shortened after a save that was admitted: the shorter text is saved", () => {
      const phone = written("Morning walk then tea and toast");
      phone.push("shared", { ...OLDER, isLost: true });
      return settles(phone.write("Morning walk", { ...OLDER, mood: 7 }));
    }],
    ["unsent page, emptied: the page goes blank", () => settles(written(""))],
    ["unsent page, emptied, and written on another device since: that text stands", () => settles(written("", { mood: null }), "Written elsewhere")],
    ["unsent page, over a page a pull brought after it was written: the texts are joined, not replaced", () => {
      const phone = signedIn(["Morning walk"]).elsewhere("Written elsewhere").write("Morning walk then tea", OLDER);
      phone.pull("shared", OLDER);
      return settles(phone);
    }],
    ["unsent page, too long to join: the row stays, takes the writing, and is saved once shortened", () => {
      const phone = written("a".repeat(TOO_LONG - 8)).begin().switched().elsewhere("Written elsewhere");
      phone.carry().sync("own").write("b".repeat(TOO_LONG - 8)).sync("own");
      return arrives(phone.write("Short again"));
    }],
    ["unsent page, first written after the copy: it waits for the first pull", () => {
      const phone = signedIn(["Morning walk"]).begin().switched().carry();
      phone.write("Slept late", { day: OTHER_DAY });
      phone.push("own");
      return arrives(phone.restart());
    }],
    ["unsent page, last confirmed not known: over another device's text the texts are joined", () => {
      const phone = unknown("Morning walk then tea").signOut("shared", "keep", OLDER).begin().switched().elsewhere("Written elsewhere");
      phone.carry().signIn("own");
      return arrives(phone);
    }],
    ["unsent page, last confirmed not known: over one of its own saves the shorter text is saved, by the first line that fits", () => {
      const phone = unknown("Morning walk then tea");
      phone.push("shared", { ...OLDER, isLost: true });
      phone.write("Morning walk", OLDER).signOut("shared", "keep", OLDER).begin().switched();
      phone.carry().signIn("own");
      return arrives(phone);
    }],
    ["unsent page, last confirmed not known, and the service has no page: it is saved", () => {
      const phone = signedIn().write("Morning walk", OLDER).signOut("shared", "keep", OLDER).begin().switched();
      phone.carry().signIn("own");
      return arrives(phone);
    }],
    ["unsent page beside an older refused save: the row is drawn", () => {
      const phone = written("a".repeat(TOO_LONG + 1));
      phone.push("shared", OLDER);
      phone.write("Morning walk then tea", OLDER).begin().carry();
      return phone.read();
    }],
    ["unsent page beside a newer refused save: the refused save is drawn", () => {
      const phone = written();
      phone.push("shared", OLDER);
      phone.write("a".repeat(TOO_LONG + 1), OLDER);
      phone.push("shared", OLDER);
      phone.begin().carry();
      return phone.read();
    }],
  ];
};

// A page cleared on one side while the other still holds writing of it. Nobody deletes words they never saw, whichever side
// they wait on, but for a clearing made up to version 16, which says nothing of what it had seen: it erases all written before
// it on a page the device held.
const clearings = () => {
  const keeps = (phone) => phone.signOut("shared", "keep", OLDER);
  const carriedOver = (phone, ...signIns) => {
    phone.carry().read();
    for (const decisions of signIns) phone.signIn("own", decisions);
    if (signIns.length > 0) phone.push("own");
    return arrives(phone);
  };
  const secret = () => signedIn(["Secret text"]);
  // "Evening", written signed out, waits as a claim beside the account's page.
  const besideAClaim = () => {
    const phone = secret().begin().carry().switched().sync("own").signOut("own", "keep").write("Evening").signIn("own", ADD);
    phone.pull("own");
    return phone;
  };
  // The older build, put back over a carried store, wrote on the page before it was cleared at journal's service.
  const lateSave = () => {
    const phone = secret().carry().restart();
    phone.sync("shared", OLDER).write("Secret text and late words", OLDER).switched().sync("own");
    return phone;
  };
  return [
    ["cleared elsewhere after the unsent page was written, by a device that had not seen it: it stands whole", () => carriedOver(secret().write("Secret text and more", OLDER).begin().switched().elsewhere(""))],
    ["cleared elsewhere after the unsent page was written, by a device that had not seen it, before a sign-out with Keep: it stands whole", () => (
      carriedOver(keeps(secret().write("Secret text and more", OLDER)).begin().switched().elsewhere(""), {}))],
    ["cleared elsewhere over the unsent page itself, which the old server had taken, its answer lost: the day is blank", () => {
      const phone = secret().write("Secret text and more", OLDER);
      phone.push("shared", { ...OLDER, isLost: true });
      return carriedOver(phone.begin().switched().elsewhere(""));
    }],
    ["cleared elsewhere over the unsent page itself, and more was written on it here since: it stands whole", () => {
      const phone = secret().write("Secret text and more", OLDER);
      phone.push("shared", { ...OLDER, isLost: true });
      return carriedOver(phone.write("Secret text and more still", OLDER).begin().switched().elsewhere(""));
    }],
    ["cleared elsewhere up to version 16, after the unsent page was written: that clearing says nothing of what it had seen, and the day is blank", () => (
      carriedOver(secret().write("Secret text and more", OLDER).elsewhere("").begin().switched()))],
    ["cleared elsewhere up to version 16, after words were written on a day the device held nothing for: they stand", () => (
      carriedOver(signedIn().write("Evening tea", OLDER).elsewhere("Written elsewhere").elsewhere("").begin().switched()))],
    ["cleared elsewhere up to version 16, over words written on a day the device held nothing for, which the old server had taken, its answer lost: they come back", () => {
      const phone = signedIn().write("Evening tea", OLDER);
      phone.push("shared", { ...OLDER, isLost: true });
      return carriedOver(phone.elsewhere("").begin().switched());
    }],
    ["cleared elsewhere up to version 16, after words were written on a day not yet read: they stand", () => (
      arrives(signedOut().elsewhere("Written elsewhere").signIn("shared", OLDER).begin().carry().write("Evening tea").elsewhere("").switched().read()))],
    ["cleared elsewhere up to version 16, after words were written on a page the device had shown and has yet to read again: the day is blank", () => {
      const phone = secret().carry().begin().draft("Secret text and more").signOut("own", "keep").signIn("own");
      return arrives(phone.write("Secret text and more").elsewhere("").switched().read());
    }],
    ["cleared elsewhere over an older build's late save, which this store took in beside words of its own: they stand", () => {
      const phone = secret().carry().write("Written first").restart();
      phone.sync("shared", OLDER).write("Secret text and late words", OLDER);
      phone.push("shared", OLDER);
      return carriedOver(phone.begin().switched().restart().elsewhere(""));
    }],
    ["cleared elsewhere before the unsent page was written: the unsent page stands whole", () => {
      const phone = secret().switched().elsewhere("").write("Secret text and more", OLDER).begin();
      return carriedOver(phone);
    }],
    ["cleared here, before a sign-out with Keep, by the only device that writes: the day is blank", () => carriedOver(keeps(secret().write("", OLDER)).begin().switched(), {})],
    ["shortened here, before a sign-out with Keep, by the only device that writes: the short text stands", () => (
      carriedOver(keeps(signedIn(["Fine words. Secret text"]).write("Fine words.", OLDER)).begin().switched(), {}))],
    ["cleared here after another device wrote words this one never saw: those words stay", () => carriedOver(secret().switched().elsewhere("Written elsewhere").write("", OLDER).begin())],
    ["cleared here after another device wrote words this one never saw, before a sign-out with Keep: those words stay", () => (
      carriedOver(keeps(secret().switched().elsewhere("Written elsewhere").write("", OLDER)).begin(), {}))],
    ["cleared elsewhere, and confirmed here, over the page an older build's late save was written on: that save stands", () => {
      const phone = lateSave().elsewhere("").sync("own").begin();
      return carriedOver(phone.restart());
    }],
    ["cleared here, and sent, where an older build's late save was not drawn: that save stands", () => carriedOver(lateSave().write("").sync("own").begin().restart())],
    ["cleared here, and not yet sent, where an older build's late save was not drawn: that save stands", () => carriedOver(lateSave().write("").begin().restart())],
    ["cleared in an older build, which draws nothing of what journal's store took since: that writing stands", () => {
      const phone = secret().carry().write("Secret text and more").restart();
      phone.sync("shared", OLDER).write("", OLDER).begin().switched();
      return carriedOver(phone.restart());
    }],
    ["cleared elsewhere by a device that had seen neither an unsent page nor the claim that meets it: both stand", () => (
      carriedOver(keeps(secret().write("Secret text and more", OLDER)).write("Evening", OLDER).begin().switched().elsewhere(""), ADD))],
    ["cleared elsewhere while a late claim waits: the claim alone, which took in no page", () => {
      const phone = keeps(secret().carry().restart()).write("Evening", OLDER).signIn("shared", { ...OLDER, ...ADD }).switched().sync("own").begin();
      phone.restart().carry().read();
      return arrives(phone.elsewhere(""));
    }],
    ["cleared elsewhere once the first of two claims settled: the second alone", () => {
      const phone = signedOut().elsewhere("Secret text").begin().switched().carry().write("First").signIn("own", ADD).write("Secret text\n\nFirst edited");
      phone.signOut("own", "keep").write("Second").signIn("own", ADD);
      phone.pull("own");
      phone.push("own");
      phone.pull("own");
      phone.step({ op: "settle", store: "own" });
      phone.push("own");
      return arrives(phone.elsewhere(""));
    }],
    ["cleared here, before a sign-out with Keep and a claim of the same day: the claim alone", () => carriedOver(keeps(secret().write("", OLDER)).write("Evening", OLDER).begin().switched(), ADD)],
    ["cleared here and elsewhere: the day is blank, and nothing is sent", () => carriedOver(secret().write("", OLDER).begin().switched().elsewhere(""))],
    ["the page's part cleared while a claim of its day waits: a blank page is saved first, and then the claim is the day", () => (
      arrives(besideAClaim().write("Evening").read()))],
    ["the page's part cleared while a claim of its day is on its way: the claim's words alone are saved", () => {
      const phone = besideAClaim();
      phone.push("own");
      return arrives(phone.write("Evening").read());
    }],
    ["the whole day cleared while a claim of it waits: the claim is asked all the same, and the day ends blank", () => arrives(besideAClaim().write("").read())],
    ...[["", (phone) => phone, "the day is blank"], [", and it was edited since", (phone) => phone.write("Secret text\n\nEvening tea"), "the edited words alone"]].map(([then, goesOn, end]) =>
      [`cleared elsewhere once a claim was answered, the answer lost${then}: sent again it writes nothing, and ${end}`, () => {
        const phone = besideAClaim();
        phone.push("own", { isLost: true });
        return arrives(goesOn(phone).elsewhere("").read());
      }]),
    ["cleared elsewhere once the old server had taken a claim, its answer lost: the service finds its receipt, and the day is blank", () => {
      const phone = signedOut().write("Secret evening", OLDER).signIn("shared", OLDER);
      phone.push("shared", { ...OLDER, isLost: true });
      return carriedOver(phone.begin().switched().elsewhere(""));
    }],
    ["cleared elsewhere while an unsent page is too long to join: the page it did not fit beside is gone, and it is saved", () => {
      const phone = secret().write("a".repeat(TOO_LONG - 8), OLDER).begin().switched().elsewhere("Written elsewhere");
      phone.carry().sync("own").elsewhere("");
      return arrives(phone);
    }],
  ];
};

// A delete in journal's own store, once its first pull is complete, erases only what stood on the page it was made on. "Secret
// text and more" is another device's, and reaches this one after the delete.
const deletes = () => {
  const inUse = () => signedIn(["Secret text"]).switched().carry().sync("own").begin();
  const writtenOn = (phone) => phone.elsewhere("Secret text and more");
  const keptAndBack = (phone) => phone.signOut("own", "keep").signIn("own");
  return [
    ["deleted here after another device wrote on: the page stays, and is drawn again", () => arrives(writtenOn(inUse()).write("").read())],
    ["edited here and deleted, neither sent: the delete goes in the edit's place, and the day is blank", () => arrives(inUse().write("Secret text edited").write("").read())],
    ["edited here and deleted, neither sent, after another device wrote on: that device's page stays", () => (
      arrives(writtenOn(inUse()).write("Secret text edited").write("").read()))],
    ["edited here and deleted, neither sent, the other device's page pulled in between and never drawn: that page stays", () => {
      const phone = writtenOn(inUse().write("Secret text edited"));
      phone.pull("own");
      return arrives(phone.read().write("").read());
    }],
    ["edited here and deleted, neither sent, then a sign-out with Keep: the delete still names the page the edit was written on, and the day is blank", () => (
      arrives(keptAndBack(inUse().write("Secret text edited").write("")).read()))],
    ["edited here and deleted, neither sent, after another device wrote on, then a sign-out with Keep: that device's page stays", () => (
      arrives(keptAndBack(writtenOn(inUse()).write("Secret text edited").write("")).read()))],
    ["deleted here, written again and deleted again, nothing sent: one delete, over the page that stands", () => arrives(inUse().write("").write("New words").write("").read())],
    ["edited here, sent, and deleted: the delete names the edit, and the day is blank", () => {
      const phone = inUse().write("Secret text edited");
      phone.push("own");
      return arrives(phone.write("").read());
    }],
    ["edited here, sent over another device's page, and deleted before that page was pulled: the edit had replaced it, and the day is blank", () => {
      const phone = writtenOn(inUse()).write("Secret text edited");
      phone.push("own", { isLost: true });
      return arrives(phone.write("").read());
    }],
    ["written here, unsent when another device deleted the day: the words come back whole, and a delete here then takes them", () => {
      const phone = inUse().write("Secret text and tea").elsewhere("").sync("own").read();
      return arrives(phone.write("").read());
    }],
    ["written here twice, unsent when another device deleted the day: the last text stands, and the first is an older version", () => (
      arrives(inUse().write("Secret text and tea").write("Secret text and coffee").elsewhere("").read()))],
    ["written and deleted here, neither sent, where another device deleted the day too: the day stays blank", () => (
      arrives(inUse().write("Secret text and tea").elsewhere("").write("").read()))],
    ["an unsent edit that retired an invitation, and a delete in its place: the invitation is retired all the same", () => (
      arrives(inUse().write("Secret text edited", { retirements: { scales: "retired" } }).write("").read()))],
    ["words taken out of a page saved but not yet pulled, while a claim of the day is on its way: they stay out", () => {
      const phone = inUse().write("Secret text and more").signOut("own", "keep").write("Evening").signIn("own", ADD);
      phone.pull("own");
      phone.step({ op: "settle", store: "own" });
      phone.push("own");
      phone.push("own");
      return arrives(phone.write("Secret text\n\nEvening").read());
    }],
  ];
};

// Words typed over a page the day may have moved on from: a draft's, which names that page, and an open editor's.
const typedOverPages = () => {
  const drafted = (text, page) => signedIn(["Morning walk"]).draft(text, { ...OLDER, typedOver: page }).begin().switched().carry();
  const inUse = () => signedIn(["Morning walk"]).switched().carry().sync("own").begin();
  const keptAndBack = (phone) => phone.signOut("own", "keep").signIn("own");
  const movedOn = (phone) => phone.elsewhere("Morning walk and bread").sync("own");
  const signedOutDraft = () => signedOut().elsewhere("Written elsewhere").switched().carry().begin().write("Morning walk").draft("Morning walk then tea");
  return [
    ["a draft typed over the account's page: saved, it takes that page's place", () => (
      arrives(drafted("Morning walk then tea", null).sync("own").write("Morning walk then tea").read()))],
    ["a draft typed over the account's page, which another device wrote on since: saved, it joins the page that stands", () => (
      arrives(movedOn(drafted("Morning walk then tea", null)).read().write("Morning walk then tea").read()))],
    ["a draft typed over the account's page, and the day deleted: the page it was typed over goes with it", () => (
      arrives(drafted("Morning walk then tea", null).sync("own").write("").read()))],
    ["a draft typed over the account's page, which another device wrote on since, and the day deleted: the page that stands stays, and nothing is sent", () => (
      arrives(movedOn(drafted("Morning walk then tea", null)).write("").read()))],
    ["a draft that names no page, an older build's: saved, it joins the page that stands", () => arrives(drafted("Tea").sync("own").write("Tea").read())],
    ["a draft that names no page, an older build's, and the day deleted: the page that stands stays, and nothing is sent", () => (
      arrives(drafted("Tea").sync("own").write("").read()))],
    ["a draft typed over a claim, through a sign-in: saved, it takes the place of the claim's words beside the account's page", () => (
      arrives(signedOutDraft().signIn("own", ADD).sync("own").read().write("Morning walk then tea").read()))],
    ["a draft typed over a claim, through a sign-in, and the day deleted: the claim's words go, and the account's page stays", () => (
      arrives(signedOutDraft().signIn("own", ADD).sync("own").write("").read()))],
    ["a draft through a sign-out with Keep, saved before its day is read: it takes the place of the page it was typed over", () => (
      arrives(keptAndBack(inUse().draft("Morning walk then tea")).write("Morning walk then tea").read()))],
    ["a draft through a sign-out with Keep, saved before its day is read, which another device wrote on since: the two are joined", () => (
      arrives(keptAndBack(inUse().draft("Morning walk then tea").elsewhere("Morning walk and bread")).write("Morning walk then tea").read()))],
    ["a draft through a sign-out with Keep, the day deleted before it is read: the page it was typed over goes with it", () => (
      arrives(keptAndBack(inUse().draft("Morning walk then tea")).write("").read()))],
    ["a draft through a sign-out with Keep, the day deleted before it is read, which another device wrote on since: that page stays", () => (
      arrives(keptAndBack(inUse().draft("Morning walk then tea").elsewhere("Morning walk and bread")).write("").read()))],
    ["a second run: a late draft is kept apart with the page it was typed over", () => {
      const phone = inUse().draft("Morning walk then tea").restart();
      return phone.draft("Late words", { ...OLDER, typedOver: "Late" }).restart().carry().read();
    }],
    ["a second run: a late draft of the words of the one here is no other draft, and the one here keeps the page it names", () => {
      const phone = inUse().draft("Morning walk then tea").restart();
      return phone.draft("Morning walk then tea", OLDER).restart().carry().read();
    }],
    ["a draft typed on goes on naming the page it was first typed over", () => (
      arrives(movedOn(inUse().draft("Morning walk then")).draft("Morning walk then tea").write("Morning walk then tea").read()))],
    ["an open editor that shows an earlier page: what is saved there joins the page that stands", () => (
      arrives(movedOn(inUse()).write("Morning walk then tea", { typedOver: "Morning walk" }).read()))],
    ["an open editor that shows an earlier page, and the day deleted there: the page that stands stays, and nothing is sent", () => (
      arrives(movedOn(inUse()).write("", { typedOver: "Morning walk" }).read()))],
    ["an open editor that shows the words that joined a page: typed on, they replace themselves there", () => (
      arrives(movedOn(inUse()).write("Tea", { typedOver: "" }).write("Tea and toast", { typedOver: "Tea" }).read()))],
    ["an open editor that shows the words that joined a page: deleted, they alone leave it", () => (
      arrives(movedOn(inUse()).write("Tea", { typedOver: "" }).write("", { typedOver: "Tea" }).read()))],
    ["words typed over an earlier page that the page that stands already holds: nothing is sent", () => (
      arrives(movedOn(inUse()).write("and bread", { typedOver: "" }).read()))],
    ["only the mood moved on: the text is replaced, and the mood stays", () => (
      arrives(inUse().elsewhere("Morning walk", { mood: 7 }).sync("own").write("Morning walk then tea", { typedOver: "Morning walk" }).read()))],
    ["a mood taken back over an earlier page goes from the page that stands", () => {
      const phone = inUse().elsewhere("Morning walk and bread", { mood: 7 }).sync("own");
      return arrives(phone.write("Morning walk then tea", { typedOver: { body: "Morning walk", mood: 7, energy: null, source: "typed" } }).read());
    }],
    ["emptied on a day the device holds nothing for, before it is read and after: nothing is sent", () => {
      const phone = signedOut().elsewhere("Written elsewhere").switched().carry().signIn("own").begin().write("");
      return arrives(arrives(phone).write("", { day: OTHER_DAY }));
    }],
    ["signed out, a draft of a day without a page names none", () => signedOut().switched().carry().begin().draft("Tea").read()],
    ["signed out, a draft typed over an earlier page joins the claim that stands, and none of it is kept apart", () => (
      signedOut().switched().carry().begin().write("Morning walk").draft("Tea", { typedOver: "" }).write("Tea").read())],
    ["signed out, words typed over an earlier page join the claim that stands, and the day stays one claim", () => {
      const phone = signedOut().switched().carry().begin().write("Morning walk").write("Tea", { typedOver: "" }).read();
      return arrives(phone.signIn("own", ADD));
    }],
  ];
};

// A person signed in writes offline, signs out with Keep, writes on the same day signed out, and signs in again.
const claimMeetsRow = () => {
  const met = (account) => {
    const phone = signedIn(...(account ? [[account]] : [])).write("morning", OLDER).signOut("shared", "keep", OLDER).write("evening", OLDER).begin().switched();
    phone.carry().read();
    phone.signIn("own", ADD);
    phone.read();
    phone.write("morning\n\nevening and more");
    return arrives(phone);
  };
  return [
    ["a claim meets an unsent page of its day, the account's page empty: one page of both", () => met()],
    ["a claim meets an unsent page of its day, the account's page the same text: one page of both", () => met("morning")],
    ["a claim meets an unsent page of its day, the account's page its beginning: one page of both", () => met("mor")],
  ];
};

const accountChanges = () => [
  ["a sign-in between a failed run and the next leaves the signed-out pages unasked for, and journal's own sign-in asks", () => {
    const phone = signedOut().elsewhere("Written elsewhere", { day: OTHER_DAY }).write("Signed out words", OLDER).begin().switched();
    phone.carry(0).signIn("shared").read();
    phone.write("Signed out words and more");
    phone.sync("shared");
    phone.restart().carry().read();
    phone.signIn("own", { decisions: { journal: "discard" } });
    return arrives(phone);
  }],
  ["a sign-out with Keep between a failed run and the next leaves the account's unsent page to the carry", () => {
    const phone = signedIn(["Morning walk"]).write("Morning walk then tea", OLDER).begin().switched();
    phone.carry(0).signOut("shared", "keep").read();
    phone.restart().carry().read();
    phone.signIn("own");
    return arrives(phone);
  }],
  ["a sign-out with Keep between a failed run and the next: the pages that account pulled go nowhere", () => {
    const phone = signedIn(["Morning walk"]).write("Evening tea", { ...OLDER, day: OTHER_DAY }).begin().carry(0).signOut("shared", "keep");
    return phone.restart().carry();
  }],
  ["the shared store met another server between a failed run and the next: the pages keep the epoch they were read under", () => {
    const phone = signedIn(["Morning walk"]).weighIn(80, OLDER).begin().switched().carry(0).sync("shared");
    return phone.restart().carry().read();
  }],
  ["a sign-in between a failed run and the next, with nothing written signed out: the account's pages are drawn, and nothing is asked", () => {
    const phone = signedIn(["Morning walk"]).write("Morning walk then tea", OLDER).signOut("shared", "keep", OLDER);
    phone.stores.shared.activeReplica.deviceRows("journal")["carry:0123456789abcdef"] = { "2026-10-01": "0123456789abcdef" };
    phone.begin().switched().carry(0).signIn("shared").read();
    return arrives(phone.restart().carry().read());
  }],
  ["a sign-out with Discard between a failed run and the next deletes gym's work and none of journal's", () => {
    const phone = signedIn(["Morning walk"]).write("Morning walk then tea", OLDER).weighIn(80, OLDER).begin().switched();
    phone.carry(0).signOut("shared", "discard").read();
    phone.restart().carry().read();
    phone.signIn("own");
    return arrives(phone);
  }],
];

export function files() {
  const cases = [...theCarry(), ...laterRuns(), ...claims(), ...unsentPages(), ...clearings(), ...deletes(), ...typedOverPages(), ...claimMeetsRow(), ...accountChanges()];
  return { "carry.json": cases.map(([name, play]) => play().vector(name)) };
}
