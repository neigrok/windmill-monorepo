# Plants one mistake at a time at the places that were turned, and tells which tests meet it.
import re, subprocess, sys

HOME = 'packages/device/crates'
STORE, DOOR = f'{HOME}/kit/src/store.rs', f'{HOME}/app/src/door.rs'
NOT_KNOWN = 'Answer::new(End::NotKnown, self.turn.followed_by(Turn::written(lane)))'
MISTAKES = [
    ('the answer of the first round is kept', STORE, 'self.answer = Some(answer);', 'self.answer.get_or_insert(answer);'),
    ('a write runs its function twice in a round', STORE, 'let (answer, gesture) = self.function.clone().run(desk)?.into_parts();', 'self.function.clone().run(desk)?;\n        let (answer, gesture) = self.function.clone().run(desk)?.into_parts();'),
    ('what was drafted is dropped and said to be done', STORE, 'Ok(Drafted::new((), gesture.map(|gesture| *gesture)))', 'drop(gesture);\n        Ok(Drafted::new((), None))'),
    ('a write does not wake the sending', STORE, 'if written.decided().is_some() {', 'if written.decided().is_some() && false {'),
    ('a write that wrote nothing wakes the sending', STORE, 'if written.decided().is_some() {', 'if written.decided().is_some() || true {'),
    ('an end nobody knows is told as not written', DOOR, NOT_KNOWN, NOT_KNOWN.replace('NotKnown', 'NotWritten')),
    ('an end nobody knows has nothing read again', DOOR, NOT_KNOWN, 'let _ = lane;\n                Answer::new(End::NotKnown, self.turn)'),
    ('what is not written is told as not known', DOOR, 'Answer::new(End::NotWritten, self.turn),', 'Answer::new(End::NotKnown, self.turn),'),
    ('a store that did not open leaves the end unknown', DOOR, 'end: WriteEnd::NotWritten,\n            turn,\n        })?', 'end: WriteEnd::NotKnown,\n            turn,\n        })?'),
    ('an act forgets to ask anew', DOOR, 'answer.followed_by(self.asks_anew())', 'answer'),
    ('a refused act is told as not written', DOOR, 'Err(refused) => Ok(Answer::new(End::Refused(refused), Turn::default())),', 'Err(_) => Ok(Answer::new(End::NotWritten, Turn::default())),'),
]

def tested():
    ran = subprocess.run(['cargo', 'test', '--all-features', '--locked', '--no-fail-fast', '-p', 'device_kit', '-p', 'device_app', '-p', 'device_testing'],
                         cwd='packages/device', stdout=subprocess.PIPE, stderr=subprocess.STDOUT, text=True, timeout=1200)
    return ran, sorted(set(re.findall(r'^test (\S+) .*FAILED', ran.stdout, re.M)))

ran, failed = tested()
if ran.returncode: sys.exit('the tree itself fails: ' + ran.stdout[-3000:])
print('the tree itself passes', flush=True)

for name, path, right, wrong in MISTAKES:
    text = open(path).read()
    if text.count(right) != 1: sys.exit(f'{name}: found {text.count(right)} times')
    open(path, 'w').write(text.replace(right, wrong))
    ran, failed = tested()
    open(path, 'w').write(text)
    if ran.returncode and not failed: print(f'DID NOT BUILD  {name}\n{ran.stdout[-1500:]}', flush=True)
    else: print(f'{"MET   " if failed else "MISSED"}  {name}: {len(failed)}  {", ".join(failed[:4])}', flush=True)
