"""Read selected pinned GN blobs; do not evaluate imports, conditions or scripts."""
import argparse
import json
import re
import subprocess
from pathlib import Path

PIN = "2fe4d01c2b1463720aaf85e6b76f5176ef3bffd8"
PATHS = (
    ".gn",
    "build/config/BUILDCONFIG.gn",
    "chrome/BUILD.gn",
    "build/config/win/visual_studio_version.gni",
    "build/toolchain/win/BUILD.gn",
    "build/toolchain/win/win_toolchain_data.gni",
)
TOKEN = re.compile(r'#[^\n]*|"(?:\\[^\n]|[^"\\\n])*"|[A-Za-z_][A-Za-z_0-9]*|\s+|.')


def scan(source):
    tokens = []
    line = 1
    for match in TOKEN.finditer(source):
        token = match[0]
        if token == '"':
            raise ValueError(f"unterminated string near line {line}")
        if not token.startswith("#") and not token.isspace():
            tokens.append((token, line))
        line += token.count("\n")
    calls = []
    for i, (token, line) in enumerate(tokens):
        if token != "exec_script" or i + 1 >= len(tokens) or tokens[i + 1][0] != "(":
            continue
        literal = None
        if i + 3 < len(tokens):
            operand = tokens[i + 2][0]
            if re.fullmatch(r'"[^"$\\]+"', operand) and tokens[i + 3][0] in (",", ")"):
                literal = operand[1:-1]
        calls.append({"line": line, "argument": literal})
    return calls


def inventory(checkout):
    def git(*args):
        return subprocess.check_output(["git", "--no-replace-objects", "-C", str(checkout), *args],
                                       timeout=15).decode("utf-8")

    if git("rev-parse", "HEAD").strip() != PIN:
        raise ValueError("Chromium checkout does not match the pinned revision")
    files = [{"path": path, "calls": scan(git("cat-file", "blob", f"{PIN}:{path}"))}
             for path in PATHS]
    return {"commit": PIN, "scope": "lexical candidates in selected files; not a GN graph", "files": files}


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("chromium_checkout", type=Path)
    args = parser.parse_args()
    try:
        result = inventory(args.chromium_checkout)
    except (OSError, ValueError, subprocess.SubprocessError) as error:
        parser.exit(1, f"GN inventory failed: {error}\n")
    print(json.dumps(result, indent=2))


if __name__ == "__main__":
    main()
