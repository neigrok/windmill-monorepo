from pathlib import Path
import sys
from tempfile import TemporaryDirectory
import unittest


sys.path.insert(0, str(Path(__file__).parents[1]))
import check_observed_models
from check_observed_models import LINE, violations


class ObservedModelTests(unittest.TestCase):
    def test_a_class_without_the_line_is_named_at_its_mark(self):
        self.assertEqual(violations(f"""
@Observable @MainActor
final class Told {{
  {LINE}
  var count = 0
}}
@MainActor @Observable public final class Untold: Listening {{
  var count = 0
}}
final class Plain {{}}
"""), [(7, "Untold")])

    def test_a_line_holds_for_its_own_class_alone(self):
        self.assertEqual(violations(f"""
@Observable final class Outer {{
  @Observable final class Inner {{
    {LINE}
  }}
}}
@Observable final class Whole {{
  {LINE}
  @Observable final class Part {{ var count = 0 }}
}}
"""), [(2, "Outer"), (9, "Part")])

    def test_the_line_in_a_comment_or_with_another_registrar_does_not_hold(self):
        self.assertEqual(violations(f"""
@Observable final class Remarked {{
  // {LINE}
}}
@Observable final class Usual {{
  {LINE.replace("DidSetRegistrar", "ObservationRegistrar")}
}}
"""), [(2, "Remarked"), (5, "Usual")])

    def test_the_check_names_the_file_and_the_class(self):
        with TemporaryDirectory() as temporary:
            source = Path(temporary).resolve() / "App"
            for root in check_observed_models.SOURCE_ROOTS:
                (source / root).resolve().mkdir(parents=True)
            model = source / "Sources/Model.swift"
            model.write_text("import Observation\n\n@Observable final class Model { var count = 0 }\n")
            with self.assertRaises(ValueError) as refused:
                check_observed_models.check(source)
            self.assertEqual(str(refused.exception),
                             f"{model}:3: error: Model tells its readers before a change is stored, and SwiftUI may leave them with the old value; "
                             f"give the class {LINE}")

    def test_every_shipped_class_has_the_line(self):
        check_observed_models.check(Path(__file__).resolve().parents[2])


if __name__ == "__main__":
    unittest.main()
