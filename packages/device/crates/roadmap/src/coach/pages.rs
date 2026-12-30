use std::collections::BTreeMap;
use std::rc::Rc;

use product_roadmap::records::Step;
use sync_core::digest::RowHash;
use sync_core::jcs::Canonical;
use sync_core::json::{Json, Object, ObjectBuilder};
use sync_core::number::Number;

use crate::coach::long_field::LongField;
use crate::coach::refusal::{CoachRefusal, RefusalCode};
use crate::coach::standing_roadmap::{StandingRoadmap, StepField};

// The members of an object while it is put together or cut.
#[derive(Clone, Default, PartialEq)]
pub struct Members(BTreeMap<Box<str>, Json>);

impl Members {
    pub fn new(object: &Json) -> Members {
        let members = object.as_object().into_iter().flat_map(Object::members);

        Members(members.cloned().collect())
    }

    pub fn with(mut self, name: &str, value: Json) -> Members {
        self.0.insert(name.into(), value);
        self
    }

    pub fn with_count(self, name: &str, count: usize) -> Members {
        self.with(name, Json::Number(Number::count(count as u64)))
    }

    pub fn holding(mut self, names: &[&str]) -> Members {
        self.0.retain(|name, _| names.contains(&&**name));
        self
    }

    pub fn without(mut self, names: &[&str]) -> Members {
        self.0.retain(|name, _| !names.contains(&&**name));
        self
    }

    pub fn get(&self, name: &str) -> Option<&Json> {
        self.0.get(name)
    }

    pub fn json(&self) -> Json {
        Json::Object(Object::new(self.0.clone()))
    }

    // How long it is as every device writes it.
    pub fn bytes(&self) -> usize {
        Canonical::new(&self.json()).as_str().len()
    }
}

// What an entry of an answer says: something made already, or a step, which is written once a page comes to it.
pub enum EntrySource<'a> {
    Made(Json),
    Step {
        roadmap: &'a StandingRoadmap<'a>,
        step: &'a Step,
        fields: &'a [StepField],
    },
}

// One object of an answer, and the member of a page that it goes under.
pub struct PageEntry<'a> {
    under: &'static str,
    source: EntrySource<'a>,
}

impl<'a> PageEntry<'a> {
    pub fn new(under: &'static str, source: EntrySource<'a>) -> PageEntry<'a> {
        PageEntry { under, source }
    }

    pub fn made(under: &'static str, json: Json) -> PageEntry<'a> {
        PageEntry::new(under, EntrySource::Made(json))
    }

    pub fn json(&self) -> Json {
        match &self.source {
            EntrySource::Made(json) => json.clone(),
            EntrySource::Step {
                roadmap,
                step,
                fields,
            } => roadmap.answered(step, fields),
        }
    }
}

// An object, or a part of one, as a page carries it.
#[derive(Clone)]
struct Placed {
    under: &'static str,
    members: Members,
    bytes: usize,
}

impl Placed {
    fn new(under: &'static str, members: Members) -> Placed {
        let bytes = members.bytes();

        Placed {
            under,
            members,
            bytes,
        }
    }
}

// Where a page starts: an object of the answer, from 0, and the part of it, from 1.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Position {
    entry: usize,
    part: usize,
}

impl Position {
    const START: Position = Position { entry: 0, part: 1 };
    const DIGEST_DIGITS: usize = 16;
    const MAX_DIGITS: usize = 9;

    fn new(entry: usize, part: usize) -> Position {
        Position { entry, part }
    }

    // The position a cursor names, with the digest it was given.
    fn parsed(cursor: &str) -> Option<(Position, &str)> {
        let mut parts = cursor.split('.');
        let (entry, part, digest) = (parts.next()?, parts.next()?, parts.next()?);
        let count = |text: &str| {
            let is_plain = text.len() <= Position::MAX_DIGITS
                && text.bytes().all(|digit| digit.is_ascii_digit())
                && (text == "0" || !text.starts_with('0'));
            is_plain.then(|| text.parse::<usize>().ok()).flatten()
        };
        let is_digest = digest.len() == Position::DIGEST_DIGITS
            && digest.bytes().all(|digit| matches!(digit, b'0'..=b'9' | b'a'..=b'f'));
        if parts.next().is_some() || !is_digest {
            return None;
        }

        let part = count(part).filter(|&part| part > 0)?;
        Some((Position::new(count(entry)?, part), digest))
    }

    fn cursor(self, digest: &str) -> String {
        format!("{}.{}.{digest}", self.entry, self.part)
    }
}

// A read's answer, given a page at a time. A page holds whole objects while they fit, and an object too long for one comes in parts, each of which takes its page alone but the last.
pub struct ReadPages<'a> {
    // The lists every page holds. An entry under any other name stands on its page by itself.
    lists: Vec<&'static str>,
    entries: Vec<PageEntry<'a>>,
    // What the pages stand on. A cursor of a roadmap that has changed in it is stale.
    read: Json,
    // What the first page alone holds.
    first: Members,
    // How many entries tell what the answer is about. Where the rest does not fit beside them, they come alone.
    opening: usize,
    placed: BTreeMap<usize, Rc<Placed>>,
    parts: BTreeMap<usize, Rc<Vec<Members>>>,
    digests: BTreeMap<Option<usize>, Rc<str>>,
}

impl<'a> ReadPages<'a> {
    pub const MAX_BYTES: usize = 16_384;
    const NAMES: [&'static str; 3] = ["id", "treeId", "folderId"];
    // Past so many cuts of one object the pager is at fault, and not the object.
    const MAX_CUTS: usize = 8;

    pub fn new(lists: Vec<&'static str>, entries: Vec<PageEntry<'a>>, read: Json) -> ReadPages<'a> {
        ReadPages {
            lists,
            entries,
            read,
            first: Members::default(),
            opening: 0,
            placed: BTreeMap::new(),
            parts: BTreeMap::new(),
            digests: BTreeMap::new(),
        }
    }

    pub fn with_first(self, first: Members) -> ReadPages<'a> {
        ReadPages { first, ..self }
    }

    pub fn with_opening(self, opening: usize) -> ReadPages<'a> {
        ReadPages { opening, ..self }
    }

    // The first page, or the one a cursor names. What the pages stand on is asked before whether there is such a page.
    pub fn page(mut self, cursor: Option<&str>, named: Option<&str>) -> Result<Json, CoachRefusal> {
        let refused = |code| match named {
            Some(named) => CoachRefusal::naming(code, named),
            None => CoachRefusal::new(code),
        };
        let Some(cursor) = cursor else {
            return Ok(self.first_page().json());
        };
        let parsed = Position::parsed(cursor);
        let (position, digest) = parsed.ok_or(refused(RefusalCode::InvalidInput))?;

        if *self.digest(position) != *digest {
            return Err(refused(RefusalCode::RoadmapChanged));
        }
        let has_page = position.entry < self.entries.len()
            && position.part <= self.parts(position.entry).len();
        if !has_page {
            return Err(refused(RefusalCode::InvalidInput));
        }
        Ok(self.page_from(position, self.entries.len()).json())
    }

    fn first_page(&mut self) -> Members {
        let whole = self.page_from(Position::START, self.entries.len());
        if whole.get("nextCursor").is_none() || self.opening == 0 {
            return whole;
        }

        self.page_from(Position::START, self.opening)
    }

    fn page_from(&mut self, start: Position, end: usize) -> Members {
        let mut taken: Vec<Rc<Placed>> = Vec::new();
        let mut entry = start.entry;
        if start.part > 1 {
            taken.push(self.part(start));
            if start.part < self.parts(entry).len() {
                let next = Position::new(entry, start.part + 1);
                return self.sent(&taken, start, Some(next));
            }
            entry += 1;
        }

        while entry < end {
            let next = Position::new(entry, 1);
            if !self.fits_alone(entry) {
                if taken.is_empty() {
                    let part = self.part(next);
                    return self.sent(&[part], start, Some(Position::new(entry, 2)));
                }
                return self.sent(&taken, start, Some(next));
            }

            taken.push(self.placed(entry));
            if self.bytes(&taken, start, self.after(entry)) > ReadPages::MAX_BYTES {
                taken.pop();
                return self.sent(&taken, start, Some(next));
            }
            entry += 1;
        }
        let next = end.checked_sub(1).and_then(|last| self.after(last));
        self.sent(&taken, start, next)
    }

    fn part(&mut self, position: Position) -> Rc<Placed> {
        let under = self.placed(position.entry).under;
        let parts = self.parts(position.entry);
        let Some(part) = parts.get(position.part - 1) else {
            unreachable!("a page starts at a part its object has");
        };

        Rc::new(Placed::new(under, part.clone()))
    }

    // The object in as many parts as it takes, or whole where it fits a page. Each part says how many there are, which is part of its length, so they are cut until that number holds.
    fn parts(&mut self, entry: usize) -> Rc<Vec<Members>> {
        if let Some(parts) = self.parts.get(&entry) {
            return parts.clone();
        }

        let mut parts = vec![self.placed(entry).members.clone()];
        if !self.fits_alone(entry) {
            let mut count = 2;
            for _ in 0..ReadPages::MAX_CUTS {
                parts = self.cut(entry, count);
                if parts.len() == count {
                    break;
                }
                count = parts.len();
            }
        }
        let parts = Rc::new(parts);
        self.parts.insert(entry, parts.clone());
        parts
    }

    // Each part but the last is filled as far as whole characters of a text and whole elements of a list go. The first names every field of the object, a long one empty where nothing of it fits, and a later one only what names the object and what goes on.
    fn cut(&mut self, entry: usize, count: usize) -> Vec<Members> {
        let whole = self.placed(entry);
        let mut fields = LongField::all(&whole.members);
        let long: Vec<&str> = fields.iter().map(LongField::name).collect();

        let mut parts = Vec::new();
        loop {
            let part = parts.len() + 1;
            let start = Position::new(entry, part);
            let base = match part {
                1 => whole.members.clone().without(&long),
                _ => {
                    fields.retain(|field| !field.is_sent());
                    whole.members.clone().holding(&ReadPages::NAMES)
                }
            };
            let base = base.with_count("part", part).with_count("parts", count);
            let empty = |base: Members, fields: &[LongField]| {
                fields.iter().fold(base, |framed, field| {
                    framed.with(field.name(), field.empty())
                })
            };
            let bytes = |frame: &Members, next: Option<Position>| {
                self.bytes(
                    &[Rc::new(Placed::new(whole.under, frame.clone()))],
                    start,
                    next,
                )
            };

            let rest: usize = fields.iter().map(LongField::bytes).sum();
            let all = bytes(&empty(base.clone(), &fields), self.after(entry)) + rest;
            if all <= ReadPages::MAX_BYTES {
                let last = fields.iter_mut().fold(base, |last, field| {
                    last.with(field.name(), field.take(ReadPages::MAX_BYTES).0)
                });
                parts.push(last);
                return parts;
            }

            let next = Some(Position::new(entry, part + 1));
            let mut frame = match part {
                1 => empty(base, &fields),
                _ => base,
            };
            let mut made = frame.clone();
            let mut used = 0;
            for field in fields.iter_mut().filter(|field| !field.is_sent()) {
                frame = frame.with(field.name(), field.empty());
                let room = ReadPages::MAX_BYTES.saturating_sub(used + bytes(&frame, next));

                let (run, taken) = field.take(room);
                if taken > 0 {
                    made = made.with(field.name(), run);
                    used += taken;
                }
                if !field.is_sent() {
                    break;
                }
            }
            if used == 0 {
                unreachable!("a part of an object carries nothing of it");
            }
            parts.push(made);
        }
    }

    // All parts of one object share a digest, which holds the object too: a part never goes on from another version of it.
    fn digest(&mut self, position: Position) -> Rc<str> {
        let is_inside = position.part > 1 && position.entry < self.entries.len();
        let inside = is_inside.then_some(position.entry);
        if let Some(digest) = self.digests.get(&inside) {
            return digest.clone();
        }

        let continued = inside.map(|entry| self.placed(entry).members.json());
        let stands = ObjectBuilder::new()
            .json("read", self.read.clone())
            .json("continues", continued.unwrap_or(Json::Null))
            .object();
        let digest = RowHash::new(&Canonical::new(&stands)).to_string();
        let digest: Rc<str> = digest[..Position::DIGEST_DIGITS].into();
        self.digests.insert(inside, digest.clone());
        digest
    }

    fn placed(&mut self, entry: usize) -> Rc<Placed> {
        let Some(made) = self.entries.get(entry) else {
            unreachable!("a page takes no entry past the last");
        };
        let placed = self
            .placed
            .entry(entry)
            .or_insert_with(|| Rc::new(Placed::new(made.under, Members::new(&made.json()))));

        placed.clone()
    }

    fn fits_alone(&mut self, entry: usize) -> bool {
        let placed = self.placed(entry);
        let start = Position::new(entry, 1);

        self.bytes(&[placed], start, self.after(entry)) <= ReadPages::MAX_BYTES
    }

    fn after(&self, entry: usize) -> Option<Position> {
        (entry + 1 < self.entries.len()).then(|| Position::new(entry + 1, 1))
    }

    fn sent(&mut self, taken: &[Rc<Placed>], start: Position, next: Option<Position>) -> Members {
        let digest = next.map(|next| (next, self.digest(next)));

        let page = self.lists.iter().fold(self.frame(taken, start), |page, &list| {
            let listed = taken.iter().filter(|placed| placed.under == list);
            page.with(
                list,
                Json::Array(listed.map(|placed| placed.members.json()).collect()),
            )
        });
        match digest {
            Some((next, digest)) => {
                page.with("nextCursor", Json::String(next.cursor(&digest).into()))
            }
            None => page,
        }
    }

    // How long the page would be: all but its lists' entries, and those with a comma between two of one list.
    fn bytes(&self, taken: &[Rc<Placed>], start: Position, next: Option<Position>) -> usize {
        let empty = Json::Array(Box::default());
        let frame = self.lists.iter().fold(self.frame(taken, start), |frame, &list| {
            frame.with(list, empty.clone())
        });
        let frame = match next {
            Some(next) => {
                let digest = "0".repeat(Position::DIGEST_DIGITS);
                frame.with("nextCursor", Json::String(next.cursor(&digest).into()))
            }
            None => frame,
        };

        let listed = self.lists.iter().map(|&list| {
            let entries = taken.iter().filter(|placed| placed.under == list);
            let bytes: usize = entries.map(|placed| placed.bytes + 1).sum();
            bytes.saturating_sub(1)
        });
        frame.bytes() + listed.sum::<usize>()
    }

    fn frame(&self, taken: &[Rc<Placed>], start: Position) -> Members {
        let first = match start == Position::START {
            true => self.first.clone(),
            false => Members::default(),
        };
        let beside = taken.iter().filter(|placed| !self.lists.contains(&placed.under));

        beside.fold(first, |frame, placed| {
            frame.with(placed.under, placed.members.json())
        })
    }
}
