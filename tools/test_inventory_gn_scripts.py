import unittest
from inventory_gn_scripts import scan

class ScanTest(unittest.TestCase):
    def test_skips_comments_and_quoted_text(self):
        text = r'''# exec_script("fake", [])
x = "exec_script(\"fake\")"
exec_script( # comment
  "//ok#name.py", [])'''
        self.assertEqual(scan(text), [{"line": 3, "argument": "//ok#name.py"}])

    def test_indirect_and_escaped_arguments_are_unknown(self):
        self.assertEqual(scan('exec_script(path, [])\nexec_script("$d/x", [])\nexec_script("a" + b, [])'),
                         [{"line": i, "argument": None} for i in range(1, 4)])

    def test_lexical_boundary_and_malformed_strings(self):
        self.assertEqual(scan('other_exec_script("x", [])'), [])
        with self.assertRaises(ValueError):
            scan('x = "unterminated')
