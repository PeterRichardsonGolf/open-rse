"""Run with python3 -I tools/test_ike_tags.py."""

import os
from pathlib import Path
import sys
import unittest

sys.dont_write_bytecode = True
sys.path.insert(0, str(Path(__file__).parent))
from ike_tags import tags


class IkeTags(unittest.TestCase):
    def test_unique_opening_tag_literals_in_binary(self):
        exe = b"MZ\xff<VersionNumber>\0</Ignore>\r\n<_Alpha>\0<VersionNumber>\0<Bad Tag>"
        self.assertEqual(tags(exe), ["VersionNumber", "_Alpha"])
        self.assertEqual(tags(exe + b"\0Field\0OtherHint\0", ["Field", "Other"]),
                         ["Field", "VersionNumber", "_Alpha"])

    def test_soaf_executable(self):
        path = os.environ.get("RR_SOAF_EXE")
        if not path:
            self.skipTest("RR_SOAF_EXE is unset")
        data = Path(path).read_bytes()
        literal = tags(data)
        self.assertIn("cloudlayertype1", literal)
        found = tags(data, ["VersionNumber", "RecruitEnemyAimFactor"])
        print(f"SOAF.exe: {len(literal)} bracket literals, {len(found) - len(literal)} checked bare names")
        self.assertIn("VersionNumber", found)
        self.assertIn("RecruitEnemyAimFactor", found)


if __name__ == "__main__":
    unittest.main()
