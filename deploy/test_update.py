import hashlib
import io
from pathlib import Path
import runpy
import tarfile
import tempfile
import unittest

updater = runpy.run_path(str(Path(__file__).with_name("hubone-update")))
archive = updater["ARCHIVE"]
candidate = updater["candidate"]
unpack = updater["unpack"]


def release(number, day):
    return {
        "tag_name": f"v0.0.0-test.{number}",
        "draft": False,
        "published_at": f"2026-12-{day:02}T12:00:00Z",
        "assets": [{"name": name, "state": "uploaded"} for name in (archive, archive + ".sha256")],
    }


class Updates(unittest.TestCase):
    def test_publication_order_and_no_downgrade(self):
        builds = [release(9, 1), release(10, 2), release(11, 3), release(12, 4)]
        builds[2]["assets"].pop()
        builds[3]["draft"] = True
        self.assertEqual(candidate(builds, "v0.0.0-test.9")[0], "v0.0.0-test.10")
        self.assertIsNone(candidate(builds, "v0.0.0-test.10"))
        self.assertIsNone(candidate(builds, "v0.0.0-test.15"))
        self.assertIsNone(candidate(builds, "v0.0.0"))

    def test_checksum_tag_and_archive_paths(self):
        with tempfile.TemporaryDirectory() as tmp:
            folder = Path(tmp)
            tag = "v0.0.0-test.10"
            for path in ["hubone/../outside", "hubone/link", "hubone/VERSION"]:
                with tarfile.open(folder / archive, "w:gz") as package:
                    entry = tarfile.TarInfo(path)
                    if path.endswith("/link"):
                        entry.type = tarfile.SYMTYPE
                        entry.linkname = "/tmp"
                    else:
                        entry.size = len(tag) - 1
                    package.addfile(entry, io.BytesIO(tag[1:].encode()))
                digest = hashlib.sha256((folder / archive).read_bytes()).hexdigest()
                checksum = folder / (archive + ".sha256")
                checksum.write_text(f"{digest}  {archive}\n")
                if path != "hubone/VERSION":
                    with self.assertRaises(ValueError):
                        unpack(folder, tag, None)
            with self.assertRaises(ValueError):
                unpack(folder, tag, "sha256:incorrect")
            with self.assertRaises(ValueError):
                unpack(folder, "v0.0.0-test.9", None)
            self.assertEqual(unpack(folder, tag, "sha256:" + digest), folder / "hubone")
            checksum.write_text(f"{digest}  other\n")
            with self.assertRaises(ValueError):
                unpack(folder, tag, None)


if __name__ == "__main__":
    unittest.main()
