import hashlib
import io
from pathlib import Path
import tarfile
import tempfile
import unittest

from audit_lab_crates import audit


class LabCrateAudit(unittest.TestCase):
    def make(self, root, files):
        archive = root / "example-1.2.3.crate"
        with tarfile.open(archive, "w:gz") as tar:
            for name, payload in (files.items() if isinstance(files, dict) else files):
                item = tarfile.TarInfo("example-1.2.3/" + name)
                if payload is None:
                    item.type = tarfile.DIRTYPE
                    tar.addfile(item)
                else:
                    item.size = len(payload)
                    tar.addfile(item, io.BytesIO(payload))
        lock = root / "Cargo.lock"
        lock.write_text(
            'version = 4\n[[package]]\nname = "example"\nversion = "1.2.3"\n'
            'source = "registry+https://github.com/rust-lang/crates.io-index"\n'
            f'checksum = "{hashlib.sha256(archive.read_bytes()).hexdigest()}"\n'
        )
        return lock, archive

    def test_checksums_and_notices(self):
        with tempfile.TemporaryDirectory() as d:
            root = Path(d)
            lock, _ = self.make(root, {
                "Cargo.toml": b'[package]\nname = "example"\nversion = "1.2.3"\nlicense = "MIT OR Apache-2.0"\n',
                "LICENSE-MIT": b"synthetic",
            })
            rows = audit(lock, [root])
            self.assertEqual([(r.package, r.license, r.notice) for r in rows],
                             [("example-1.2.3", "MIT OR Apache-2.0", True)])

    def test_missing_notice_is_reported_without_rewriting_expression(self):
        with tempfile.TemporaryDirectory() as d:
            root = Path(d)
            lock, _ = self.make(root, {
                "Cargo.toml": b'[package]\nname = "example"\nversion = "1.2.3"\nlicense = "(MIT OR Apache-2.0) AND Unicode-3.0"\n'
            })
            self.assertFalse(audit(lock, [root])[0].notice)
            self.assertEqual(audit(lock, [root])[0].license, "(MIT OR Apache-2.0) AND Unicode-3.0")

    def test_missing_then_changed_archive_refuses_evidence(self):
        with tempfile.TemporaryDirectory() as d:
            root = Path(d)
            lock, archive = self.make(root, {"Cargo.toml": b'[package]\nname = "example"\nversion = "1.2.3"\nlicense = "MIT"\n'})
            with self.assertRaisesRegex(ValueError, "checksum"):
                archive.write_bytes(b"not the archive in the lock")
                audit(lock, [root])
            archive.unlink()
            with self.assertRaisesRegex(ValueError, "ausente"):
                audit(lock, [root])


    def test_manifest_identity_must_match_even_if_checksum_matches(self):
        for name, version in (("other", "1.2.3"), ("example", "9.0.0")):
            with self.subTest(name=name, version=version), tempfile.TemporaryDirectory() as d:
                root = Path(d)
                manifest = f'[package]\nname = "{name}"\nversion = "{version}"\nlicense = "MIT"\n'
                lock, _ = self.make(root, {"Cargo.toml": manifest.encode()})
                with self.assertRaisesRegex(ValueError, "identidade"):
                    audit(lock, [root])

    def test_manifest_must_be_one_regular_member(self):
        manifest = b'[package]\nname = "example"\nversion = "1.2.3"\nlicense = "MIT"\n'
        cases = {
            "duplicate": [("Cargo.toml", manifest), ("Cargo.toml", manifest)],
            "directory": [("Cargo.toml", None)],
            "missing": [("README.md", b"synthetic")],
        }
        for case, files in cases.items():
            with self.subTest(case=case), tempfile.TemporaryDirectory() as d:
                root = Path(d)
                lock, _ = self.make(root, files)
                with self.assertRaisesRegex(ValueError, "manifesto regular único"):
                    audit(lock, [root])

    def test_similar_prefix_is_not_a_notice(self):
        with tempfile.TemporaryDirectory() as d:
            root = Path(d)
            lock, _ = self.make(root, {
                "Cargo.toml": b'[package]\nname = "example"\nversion = "1.2.3"\nlicense = "MIT"\n',
                "LICENSED-FEATURES.txt": b"synthetic",
                "LICENSE_CHECK.rs": b"synthetic",
            })
            self.assertFalse(audit(lock, [root])[0].notice)

    def test_declared_notice_file_with_arbitrary_name_exists(self):
        with tempfile.TemporaryDirectory() as d:
            root = Path(d)
            lock, _ = self.make(root, {
                "Cargo.toml": b'[package]\nname = "example"\nversion = "1.2.3"\nlicense-file = "legal/terms.txt"\n',
                "legal/terms.txt": b"synthetic",
            })
            self.assertTrue(audit(lock, [root])[0].notice)

    def test_missing_or_invalid_declared_notice_is_rejected(self):
        for name in ("legal/terms.txt", "../LICENSE", "/LICENSE"):
            with self.subTest(name=name), tempfile.TemporaryDirectory() as d:
                root = Path(d)
                lock, _ = self.make(root, {
                    "Cargo.toml": f'[package]\nname = "example"\nversion = "1.2.3"\nlicense-file = "{name}"\n'.encode(),
                    "LICENSE-MIT": b"an unrelated synthetic notice",
                })
                with self.assertRaisesRegex(ValueError, "license-file"):
                    audit(lock, [root])


if __name__ == "__main__":
    unittest.main()
