# How Coach's provider of the release drives says its answer. No program runs, so CI runs this.
import threading
from types import SimpleNamespace
import unittest

from release_stack import Provider


class ProviderTest(unittest.TestCase):
    def test_an_answer_comes_at_once_unless_the_drive_holds_it_in_the_middle(self):
        provider = Provider.__new__(Provider)
        goes_on = threading.Event()
        provider.server = SimpleNamespace(stack=SimpleNamespace(goes_on=goes_on))

        goes_on.set()
        self.assertEqual(["One small task a day is enough."], list(provider.words()))

        goes_on.clear()
        held = provider.words()
        self.assertEqual("One small task ", next(held))
        goes_on.set()
        self.assertEqual(["a day is enough."], list(held))


if __name__ == "__main__":
    unittest.main()
