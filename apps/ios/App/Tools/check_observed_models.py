import argparse
from pathlib import Path

from swift_tokens import tokens


SOURCE_ROOTS = ("Sources", "WorkoutActivityWidget", "WorkoutActivityShared", "../Sync/Sources")
LINE = "@ObservationIgnored private let _$observationRegistrar = DidSetRegistrar()"
REGISTRAR = [token.value for token in tokens(LINE)]


# Each class marked `@Observable` whose own body lacks LINE, a class nested in it aside: the line of its mark and its name.
def violations(source):
    items = tokens(source)
    values = [item.value for item in items]
    issues = []
    for index, item in enumerate(items):
        if values[index:index + 2] != ["@", "Observable"]:
            continue
        declared = values.index("class", index)
        place = values.index("{", declared) + 1
        depth, body = 1, []
        while depth and place < len(values):
            depth += (values[place] == "{") - (values[place] == "}")
            if depth == 1:
                body.append(values[place])
            place += 1
        if not any(body[start:start + len(REGISTRAR)] == REGISTRAR for start in range(len(body))):
            issues.append((item.line, values[declared + 1]))
    return issues


def check(source):
    failures = []
    for directory in SOURCE_ROOTS:
        root = (source / directory).resolve()
        if not root.is_dir():
            raise ValueError(f"Missing source directory: {root}")
        for path in sorted(root.rglob("*.swift")):
            failures += [f"{path}:{line}: error: {name} tells its readers before a change is stored, and SwiftUI may leave them "
                         f"with the old value; give the class {LINE}" for line, name in violations(path.read_text())]
    if failures:
        raise ValueError("\n".join(failures))


if __name__ == "__main__":
    parser = argparse.ArgumentParser()
    parser.add_argument("--source", type=Path, default=Path(__file__).resolve().parents[1])
    args = parser.parse_args()
    try:
        check(args.source.resolve())
    except (OSError, ValueError) as error:
        raise SystemExit(str(error))
    print("Observed model check passed: every @Observable class tells its readers once a change is stored.")
