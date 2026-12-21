import unittest

from inventory_chromium_deps import inspect


class StaticDeps(unittest.TestCase):
    def test_unique_git_and_artifact_paths(self):
        source = """
raise RuntimeError("must not execute")
deps = {
    "src/native/a": Var("url"),
    "src/asset": {"dep_type": "cipd", "condition": "checkout_win"},
}
"""
        report = inspect(source, {"native/a"}, {"native/a"})
        self.assertEqual(report["gitlinks"], 1)
        self.assertEqual(report["artifacts"], {"cipd": 1})
        self.assertEqual(report["paths"][0], {"path": "asset", "kind": "cipd", "line": 5,
                                             "condition": "checkout_win"})

    def test_rejects_duplicate_dynamic_and_implicit_artifact_paths(self):
        for source in (
            'deps = {"src/a": "one", "src/a": "two"}',
            'deps = {Var("key"): "one"}',
            'deps = {"src/a": "no_gitlink"}',
            'deps = {"src/../a": {"dep_type": "gcs"}}',
            'deps = {"src/a": {"dep_type": "cipd", "dep_type": "gcs"}}',
        ):
            with self.subTest(source=source), self.assertRaises(ValueError):
                inspect(source, set(), set())

    def test_rejects_mismatch_with_either_source_of_gitlinks(self):
        for links, modules in (({"a"}, set()), ({"a"}, {"a"})):
            with self.subTest(links=links, modules=modules), self.assertRaises(ValueError):
                inspect('deps = {}', links, modules)
