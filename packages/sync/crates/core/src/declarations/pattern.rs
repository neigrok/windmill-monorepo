use std::{iter, mem, str};

use crate::errors::{PatternError, PatternFault, ValueFault};
use crate::json::Json;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Pattern {
    source: Box<str>,
    steps: Box<[Step]>,
}

impl Pattern {
    pub const MAX_REPEAT: usize = 65_535;
    pub const MAX_DEPTH: usize = 64;
    pub const MAX_STEPS: usize = 262_144;
    const SYNTAX_CHARACTERS: &[u8] = b"^$\\.*+?()[]{}|/";

    pub fn new(source: &str) -> Result<Self, PatternError> {
        if !source.bytes().all(|byte| matches!(byte, 0x20..=0x7e)) {
            return Err(PatternError::new(source, PatternFault::NotPrintable));
        }
        let Some(body) = source.strip_prefix('^').and_then(|rest| rest.strip_suffix('$')) else {
            return Err(PatternError::new(source, PatternFault::Anchors));
        };

        let root = Node::new(body.as_bytes()).map_err(|fault| PatternError::new(source, fault))?;
        let steps_length = root.size().saturating_add(1);
        if steps_length > Self::MAX_STEPS {
            let fault = PatternFault::TooLarge {
                steps: steps_length,
                max_steps: Self::MAX_STEPS,
            };
            return Err(PatternError::new(source, fault));
        }

        let mut steps = Vec::with_capacity(steps_length);
        root.compile(&mut steps);
        steps.push(Step::Match);

        Ok(Self {
            source: source.into(),
            steps: steps.into_boxed_slice(),
        })
    }

    pub fn source(&self) -> &str {
        &self.source
    }

    fn steps(&self) -> &[Step] {
        &self.steps
    }

    pub fn matches(&self, text: &str) -> bool {
        let mut matcher = Matcher::new(self);
        matcher.feed(text);
        matcher.accepts()
    }

    // D-8: an id of this pattern is a string it matches whole.
    pub fn check_id(&self, id: &Json) -> Result<(), ValueFault> {
        let Json::String(text) = id else {
            return Err(ValueFault::NotAStringId(id.kind()));
        };
        if !self.matches(text) {
            return Err(ValueFault::OffPattern(self.source.clone()));
        }

        Ok(())
    }
}

// A Pike machine without captures: the set of steps the input so far reaches, stepped in buffers it owns.
pub struct Matcher<'a> {
    steps: &'a [Step],
    current: StepSet,
    next: StepSet,
    unvisited: Vec<usize>,
}

impl<'a> Matcher<'a> {
    pub fn new(pattern: &'a Pattern) -> Self {
        let steps = pattern.steps();
        let mut matcher = Self {
            steps,
            current: StepSet::new(steps.len()),
            next: StepSet::new(steps.len()),
            unvisited: Vec::new(),
        };
        matcher.restart();

        matcher
    }

    pub fn restart(&mut self) {
        self.current.clear();
        self.current.reach(self.steps, 0, &mut self.unvisited);
    }

    pub fn feed(&mut self, text: &str) {
        for byte in text.bytes() {
            if self.is_stuck() {
                return;
            }

            self.next.clear();
            for at in self.current.ones() {
                if matches!(self.steps[at], Step::Byte(set) if set.contains(byte)) {
                    self.next.reach(self.steps, at + 1, &mut self.unvisited);
                }
            }
            mem::swap(&mut self.current, &mut self.next);
        }
    }

    // The reached steps cycle under a repeated text, so a run near 2^53 costs only its cycle's feeds.
    pub fn feed_repeated(&mut self, text: &str, times: u64) {
        let mut saved = self.current.clone();
        let mut saved_at = 0_u64;
        let mut fed = 0_u64;
        while fed < times {
            self.feed(text);
            fed += 1;
            if self.is_stuck() {
                return;
            }

            if self.current == saved {
                let period = fed - saved_at;
                let leftover_count = (times - fed) % period;
                (0..leftover_count).for_each(|_| self.feed(text));
                return;
            }
            if fed.is_power_of_two() {
                saved.clone_from(&self.current);
                saved_at = fed;
            }
        }
    }

    pub fn is_stuck(&self) -> bool {
        self.current.is_empty()
    }

    pub fn accepts(&self) -> bool {
        self.current.contains(self.steps.len() - 1)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Step {
    Byte(AsciiSet),
    Split(usize, usize),
    Jump(usize),
    Match,
}

// The steps a matcher has reached, one bit per step.
#[derive(Clone, Debug, PartialEq, Eq)]
struct StepSet {
    words: Vec<u64>,
}

impl StepSet {
    fn new(steps_length: usize) -> Self {
        Self {
            words: vec![0; steps_length.div_ceil(64)],
        }
    }

    fn contains(&self, step: usize) -> bool {
        self.words[step / 64] & (1 << (step % 64)) != 0
    }

    fn insert(&mut self, step: usize) -> bool {
        let added = !self.contains(step);
        self.words[step / 64] |= 1 << (step % 64);
        added
    }

    fn is_empty(&self) -> bool {
        self.words.iter().all(|&word| word == 0)
    }

    fn clear(&mut self) {
        self.words.fill(0);
    }

    // The steps in the set, lowest first, read off each word's set bits.
    fn ones(&self) -> impl Iterator<Item = usize> + '_ {
        self.words.iter().enumerate().flat_map(|(index, &word)| {
            let mut rest = word;
            iter::from_fn(move || {
                if rest == 0 {
                    return None;
                }

                let bit = rest.trailing_zeros() as usize;
                rest &= rest - 1;
                Some(index * 64 + bit)
            })
        })
    }

    // `start` and every step it reaches without input, walked on the caller's stack.
    fn reach(&mut self, steps: &[Step], start: usize, unvisited: &mut Vec<usize>) {
        unvisited.clear();
        unvisited.push(start);
        while let Some(at) = unvisited.pop() {
            if !self.insert(at) {
                continue;
            }

            match steps[at] {
                Step::Split(first, second) => unvisited.extend([second, first]),
                Step::Jump(target) => unvisited.push(target),
                Step::Byte(_) | Step::Match => {}
            }
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct AsciiSet(u128);

impl AsciiSet {
    fn byte(byte: u8) -> Self {
        Self(1 << byte)
    }

    fn contains(self, byte: u8) -> bool {
        byte < 128 && self.0 & (1 << byte) != 0
    }

    // The bracket class opened at `open`, with the index of its closing `]`.
    fn class(body: &[u8], open: usize) -> Result<(Self, usize), PatternFault> {
        if matches!(body.get(open + 1), Some(b'^' | b':')) {
            return Err(PatternFault::NegatedClass(open));
        }

        let mut items = Vec::new();
        let mut at = open + 1;
        while let Some(&byte) = body.get(at).filter(|&&byte| byte != b']') {
            match byte {
                b'\\' => {
                    let escaped = body.get(at + 1).filter(|escaped| {
                        Pattern::SYNTAX_CHARACTERS.contains(*escaped) || **escaped == b'-'
                    });
                    let Some(&escaped) = escaped else {
                        return Err(PatternFault::ClassEscape(at));
                    };
                    items.push(ClassItem::Literal(escaped));
                    at += 2;
                }
                b'[' | b'&' | b'~' => {
                    return Err(PatternFault::ClassOperator(char::from(byte), at));
                }
                b'-' => {
                    items.push(ClassItem::Dash);
                    at += 1;
                }
                _ => {
                    items.push(ClassItem::Literal(byte));
                    at += 1;
                }
            }
        }
        if at == body.len() {
            return Err(PatternFault::UnclosedClass(open));
        }
        if items.is_empty() {
            return Err(PatternFault::EmptyClass(open));
        }
        if body[open + 1..at].windows(2).any(|pair| pair == b"--") {
            return Err(PatternFault::DoubledDash(open));
        }

        let last = items.len() - 1;
        for index in 1..last {
            if items[index] != ClassItem::Dash {
                continue;
            }

            let ClassItem::Literal(low) = items[index - 1] else {
                unreachable!("a dash beside a dash is a doubled dash");
            };
            let ClassItem::Literal(high) = items[index + 1] else {
                unreachable!("a dash beside a dash is a doubled dash");
            };
            if low > high {
                return Err(PatternFault::ReversedRange {
                    at: open,
                    low: char::from(low),
                    high: char::from(high),
                });
            }
            if items.get(index + 2) == Some(&ClassItem::Dash) && index + 2 != last {
                return Err(PatternFault::ChainedRange(open));
            }
        }

        let mut set = 0_u128;
        let mut index = 0;
        while let Some(&item) = items.get(index) {
            match (item, items.get(index + 1), items.get(index + 2)) {
                (
                    ClassItem::Literal(low),
                    Some(ClassItem::Dash),
                    Some(&ClassItem::Literal(high)),
                ) => {
                    set |= (low..=high).fold(0, |bits, byte| bits | 1 << byte);
                    index += 3;
                }
                (ClassItem::Literal(byte), _, _) => {
                    set |= 1 << byte;
                    index += 1;
                }
                (ClassItem::Dash, _, _) => {
                    set |= 1 << b'-';
                    index += 1;
                }
            }
        }

        Ok((Self(set), at))
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum ClassItem {
    Literal(u8),
    Dash,
}

struct Quantifier {
    min: usize,
    max: Option<usize>,
    length: usize,
}

impl Quantifier {
    // `?`, `*`, `+`, `{n}`, `{n,}` or `{n,m}` at `at`, each count at most Pattern::MAX_REPEAT.
    fn new(body: &[u8], at: usize) -> Result<Self, PatternFault> {
        let text = &body[at..];
        match text.first() {
            Some(b'?') => {
                return Ok(Self {
                    min: 0,
                    max: Some(1),
                    length: 1,
                });
            }
            Some(b'*') => {
                return Ok(Self {
                    min: 0,
                    max: None,
                    length: 1,
                });
            }
            Some(b'+') => {
                return Ok(Self {
                    min: 1,
                    max: None,
                    length: 1,
                });
            }
            Some(_) | None => {}
        }

        let Some(close_at) = text.iter().position(|&byte| byte == b'}') else {
            return Err(PatternFault::MalformedCount(at));
        };
        let counts = &text[1..close_at];
        let comma_at = counts.iter().position(|&byte| byte == b',');
        let low = &counts[..comma_at.unwrap_or(counts.len())];
        let high = comma_at.map(|comma_at| &counts[comma_at + 1..]);
        let digits = low.iter().chain(high.unwrap_or_default()).all(u8::is_ascii_digit);
        if low.is_empty() || !digits {
            return Err(PatternFault::MalformedCount(at));
        }

        let beyond = PatternFault::CountBeyond {
            at,
            max_repeat: Pattern::MAX_REPEAT,
        };
        let min = str::from_utf8(low).ok().and_then(|low| low.parse::<usize>().ok());
        let Some(min) = min.filter(|&min| min <= Pattern::MAX_REPEAT) else {
            return Err(beyond);
        };
        let length = close_at + 1;

        match high {
            None => Ok(Self {
                min,
                max: Some(min),
                length,
            }),
            Some([]) => Ok(Self {
                min,
                max: None,
                length,
            }),
            Some(high) => {
                let max = str::from_utf8(high).ok().and_then(|high| high.parse::<usize>().ok());
                let Some(max) = max.filter(|&max| max <= Pattern::MAX_REPEAT) else {
                    return Err(beyond);
                };
                if max < min {
                    return Err(PatternFault::ReversedCount { at, min, max });
                }
                Ok(Self {
                    min,
                    max: Some(max),
                    length,
                })
            }
        }
    }

    fn length(&self) -> usize {
        self.length
    }

    fn repeat(&self, node: Node) -> Node {
        Node::Repeat {
            node: Box::new(node),
            min: self.min,
            max: self.max,
        }
    }
}

#[derive(Default)]
struct Group {
    alternatives: Vec<Vec<Node>>,
    items: Vec<Node>,
}

impl Group {
    fn push(&mut self, node: Node) {
        self.items.push(node);
    }

    fn pop(&mut self) -> Option<Node> {
        self.items.pop()
    }

    fn alternate(&mut self) {
        let alternative = mem::take(&mut self.items);
        self.alternatives.push(alternative);
    }

    fn into_node(mut self) -> Node {
        if self.alternatives.is_empty() {
            return Node::Sequence(self.items);
        }

        self.alternatives.push(self.items);
        Node::Choice(self.alternatives.into_iter().map(Node::Sequence).collect())
    }
}

enum Node {
    Class(AsciiSet),
    Sequence(Vec<Node>),
    Choice(Vec<Node>),
    Repeat {
        node: Box<Node>,
        min: usize,
        max: Option<usize>,
    },
}

impl Node {
    // The tree of a pattern's body between its anchors, groups at most Pattern::MAX_DEPTH deep.
    fn new(body: &[u8]) -> Result<Self, PatternFault> {
        let mut outer: Vec<Group> = Vec::new();
        let mut group = Group::default();
        let mut quantifiable = false;
        let mut at = 0;
        while let Some(&byte) = body.get(at) {
            match byte {
                b'\\' => {
                    let escaped = body
                        .get(at + 1)
                        .filter(|escaped| Pattern::SYNTAX_CHARACTERS.contains(*escaped));
                    let Some(&escaped) = escaped else {
                        return Err(PatternFault::Escape(at));
                    };
                    group.push(Node::Class(AsciiSet::byte(escaped)));
                    at += 2;
                    quantifiable = true;
                }
                b'[' => {
                    let (set, close_at) = AsciiSet::class(body, at)?;
                    group.push(Node::Class(set));
                    at = close_at + 1;
                    quantifiable = true;
                }
                b'(' => {
                    let non_capturing = body.get(at + 1..at + 3) == Some(b"?:".as_slice());
                    if body.get(at + 1) == Some(&b'?') && !non_capturing {
                        return Err(PatternFault::Group(at));
                    }
                    if outer.len() == Pattern::MAX_DEPTH {
                        return Err(PatternFault::TooDeep {
                            at,
                            max_depth: Pattern::MAX_DEPTH,
                        });
                    }
                    outer.push(mem::take(&mut group));
                    at += if non_capturing { 3 } else { 1 };
                    quantifiable = false;
                }
                b')' => {
                    let Some(enclosing) = outer.pop() else {
                        return Err(PatternFault::Unopened(at));
                    };
                    let closed = mem::replace(&mut group, enclosing).into_node();
                    group.push(closed);
                    at += 1;
                    quantifiable = true;
                }
                b'|' => {
                    if outer.is_empty() {
                        return Err(PatternFault::Alternation(at));
                    }
                    group.alternate();
                    at += 1;
                    quantifiable = false;
                }
                b'?' | b'*' | b'+' | b'{' => {
                    let quantifier = Quantifier::new(body, at)?;
                    let Some(operand) = group.pop().filter(|_| quantifiable) else {
                        return Err(PatternFault::NothingToRepeat(at));
                    };
                    group.push(quantifier.repeat(operand));
                    at += quantifier.length();
                    quantifiable = false;
                }
                b'^' | b'$' | b'.' | b']' | b'}' => {
                    return Err(PatternFault::Literal(char::from(byte), at));
                }
                _ => {
                    group.push(Node::Class(AsciiSet::byte(byte)));
                    at += 1;
                    quantifiable = true;
                }
            }
        }
        if !outer.is_empty() {
            return Err(PatternFault::Unclosed(outer.len()));
        }

        Ok(group.into_node())
    }

    // The steps the node compiles to, saturating, so a pattern is measured before it is built.
    fn size(&self) -> usize {
        match self {
            Self::Class(_) => 1,
            Self::Sequence(nodes) => {
                nodes.iter().fold(0, |size, node| size.saturating_add(node.size()))
            }
            Self::Choice(nodes) => {
                let branches =
                    nodes.iter().fold(0_usize, |size, node| size.saturating_add(node.size()));
                let links = 2 * (nodes.len() - 1);
                branches.saturating_add(links)
            }
            Self::Repeat { node, min, max } => {
                let once = node.size();
                let required = once.saturating_mul(*min);
                let optional = match max {
                    Some(max) => once.saturating_add(1).saturating_mul(max - min),
                    None => once.saturating_add(2),
                };
                required.saturating_add(optional)
            }
        }
    }

    fn compile(&self, steps: &mut Vec<Step>) {
        match self {
            Self::Class(set) => steps.push(Step::Byte(*set)),
            Self::Sequence(nodes) => nodes.iter().for_each(|node| node.compile(steps)),
            Self::Choice(nodes) => {
                let mut exits = Vec::with_capacity(nodes.len());
                let Some((last, branches)) = nodes.split_last() else {
                    unreachable!("a choice has two branches");
                };
                for node in branches {
                    let split = steps.len();
                    steps.push(Step::Split(0, 0));
                    node.compile(steps);
                    exits.push(steps.len());
                    steps.push(Step::Jump(0));
                    steps[split] = Step::Split(split + 1, steps.len());
                }
                last.compile(steps);

                let end = steps.len();
                exits.into_iter().for_each(|exit| steps[exit] = Step::Jump(end));
            }
            Self::Repeat { node, min, max } => {
                (0..*min).for_each(|_| node.compile(steps));

                let mut splits = Vec::new();
                match max {
                    Some(max) => {
                        for _ in *min..*max {
                            splits.push(steps.len());
                            steps.push(Step::Split(0, 0));
                            node.compile(steps);
                        }
                    }
                    None => {
                        let split = steps.len();
                        splits.push(split);
                        steps.push(Step::Split(0, 0));
                        node.compile(steps);
                        steps.push(Step::Jump(split));
                    }
                }

                let end = steps.len();
                splits.into_iter().for_each(|split| steps[split] = Step::Split(split + 1, end));
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_pattern_matches_the_whole_value_by_ascii_atoms() {
        let id = Pattern::new("^[A-Za-z0-9_-]{8,64}$").unwrap();
        let date = Pattern::new("^[0-9]{4}-[0-9]{2}-[0-9]{2}$").unwrap();
        let slug = Pattern::new("^[a-z][a-z0-9]*(-[a-z0-9]+)*$").unwrap();
        let choice = Pattern::new("^(?:ab|a)(c|)\\.?$").unwrap();
        let escaped = Pattern::new("^[\\.\\-]$").unwrap();

        let matched = [
            id.matches("abcd_-12"),
            id.matches("abcd_-1"),
            id.matches(&"a".repeat(65)),
            id.matches("abcd\u{e9}fgh"),
            date.matches("2026-01-31"),
            date.matches("2026-01-31\n"),
            slug.matches("big-task-2"),
            slug.matches("big--task"),
            choice.matches("abc."),
            choice.matches("a"),
            choice.matches("b"),
            escaped.matches("."),
            escaped.matches("-"),
            escaped.matches("\\"),
        ];

        assert_eq!(
            matched,
            [
                true, false, false, false, true, false, true, false, true, true, false, true, true,
                false
            ]
        );
    }

    #[test]
    fn a_pattern_keeps_to_the_portable_subset() {
        let sources = [
            "abc",
            "^a.b$",
            "^\\d+$",
            "^\\-$",
            "^[^a]$",
            "^[b-a]$",
            "^[a-c-e]$",
            "^[a--]$",
            "^[]$",
            "^a|b$",
            "^(?=a)$",
            "^a+?$",
            "^(*a)$",
            "^a{2,1}$",
            "^a{65536}$",
            "^a{,3}$",
            "^(a$",
            "^a)$",
            "^\u{e9}$",
            "^[a&&b]$",
            "^[ab$",
        ];
        let refused = sources.map(|source| Pattern::new(source).err().map(|error| error.fault()));
        let admitted = [
            "^$",
            "^[a-]$",
            "^[-a-c]$",
            "^[\\]\\-]$",
            "^()*$",
            "^a{65535}$",
            "^[a-b-]$",
            "^[a-a]$",
        ]
        .map(|source| Pattern::new(source).is_ok());

        assert_eq!(
            refused,
            [
                Some(PatternFault::Anchors),
                Some(PatternFault::Literal('.', 1)),
                Some(PatternFault::Escape(0)),
                Some(PatternFault::Escape(0)),
                Some(PatternFault::NegatedClass(0)),
                Some(PatternFault::ReversedRange {
                    at: 0,
                    low: 'b',
                    high: 'a'
                }),
                Some(PatternFault::ChainedRange(0)),
                Some(PatternFault::DoubledDash(0)),
                Some(PatternFault::EmptyClass(0)),
                Some(PatternFault::Alternation(1)),
                Some(PatternFault::Group(0)),
                Some(PatternFault::NothingToRepeat(2)),
                Some(PatternFault::NothingToRepeat(1)),
                Some(PatternFault::ReversedCount {
                    at: 1,
                    min: 2,
                    max: 1
                }),
                Some(PatternFault::CountBeyond {
                    at: 1,
                    max_repeat: 65_535
                }),
                Some(PatternFault::MalformedCount(1)),
                Some(PatternFault::Unclosed(1)),
                Some(PatternFault::Unopened(1)),
                Some(PatternFault::NotPrintable),
                Some(PatternFault::ClassOperator('&', 2)),
                Some(PatternFault::UnclosedClass(0)),
            ]
        );
        assert_eq!(admitted, [true; 8]);
    }

    #[test]
    fn a_pattern_beyond_the_step_bound_is_refused_before_it_is_built() {
        let refused = ["^(a{65535}){65535}$", "^(a|b|c|d){65535}$"]
            .map(|source| Pattern::new(source).err().map(|error| error.fault()));

        assert_eq!(
            refused,
            [
                Some(PatternFault::TooLarge {
                    steps: 4_294_836_226,
                    max_steps: 262_144
                }),
                Some(PatternFault::TooLarge {
                    steps: 655_351,
                    max_steps: 262_144
                }),
            ]
        );
    }

    #[test]
    fn a_repeated_run_answers_as_the_whole_run_would_once_its_steps_cycle() {
        let unbounded = Pattern::new("^x_[a-z]+$").unwrap();
        let bounded = Pattern::new("^x_[a-z]{1,16}$").unwrap();
        let even = Pattern::new("^(aa)+$").unwrap();
        let thirds = Pattern::new("^(aaa)+$").unwrap();

        let runs = [
            (&unbounded, "x_", 1_000_000_000),
            (&bounded, "x_", 16),
            (&bounded, "x_", 17),
            (&even, "", 10),
            (&even, "", 11),
            (&thirds, "", 12),
            (&thirds, "", 13),
            (&thirds, "", 18),
        ];
        let answers = runs.map(|(pattern, prefix, times)| {
            let mut matcher = Matcher::new(pattern);
            matcher.feed(prefix);
            matcher.feed_repeated("a", times);
            matcher.accepts()
        });

        assert_eq!(answers, [true, true, false, true, false, true, false, true]);
    }
}
