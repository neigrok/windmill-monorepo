import argparse
import json
from pathlib import Path
import subprocess
import tempfile

# Each failed test of a result bundle as an error annotation the run page names it by, then its failure text and, for a UI
# test, the app hierarchy its screen held at the failure.


def escaped(text, title=False):
    text = text.replace("%", "%25").replace("\r", "%0D").replace("\n", "%0A")
    return text.replace(":", "%3A").replace(",", "%2C") if title else text


def annotation(test, failure):
    lines = failure.strip().splitlines()
    return f"::error title={escaped(test, title=True)}::{escaped(lines[0] if lines else 'failed')}"


def failures(bundle, run=subprocess.run):
    summary = json.loads(run(["xcrun", "xcresulttool", "get", "test-results", "summary", "--path", str(bundle)],
                             check=True, capture_output=True, text=True).stdout)
    found = {}
    for failure in summary.get("testFailures", []):
        found.setdefault(failure["testIdentifierString"], []).append(failure["failureText"])
    return found


def hierarchies(bundle, test):
    exported = Path(tempfile.mkdtemp())
    subprocess.run(["xcrun", "xcresulttool", "export", "attachments", "--path", str(bundle), "--output-path", str(exported),
                    "--test-id", test], check=True, stdout=subprocess.DEVNULL)
    return [(exported / attachment["exportedFileName"]).read_text()
            for entry in json.loads((exported / "manifest.json").read_text()) for attachment in entry["attachments"]
            if attachment["suggestedHumanReadableName"].startswith("App UI hierarchy")]


def main():
    parser = argparse.ArgumentParser(description="Name each failed test of the result bundles on the run page and show it.")
    parser.add_argument("bundles", nargs="+", type=Path)
    for bundle in parser.parse_args().bundles:
        if not bundle.exists():
            print(f"No result bundle at {bundle}: its tests did not run.")
            continue
        for test, texts in failures(bundle).items():
            print(annotation(test, texts[0]))
            print(f"::group::{test}")
            print("\n".join(texts))
            for hierarchy in hierarchies(bundle, test):
                print(hierarchy)
            print("::endgroup::")


if __name__ == "__main__":
    main()
