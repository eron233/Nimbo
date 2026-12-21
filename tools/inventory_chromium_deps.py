"""Inventory static DEPS declarations at an exact commit; execute no DEPS or hooks."""
import argparse
import ast
from collections import Counter
import json
from pathlib import Path
import re
import subprocess


def literal_mapping(node):
    if not isinstance(node, ast.Dict):
        raise ValueError("dicionário estático obrigatório")
    result = {}
    for key, value in zip(node.keys, node.values, strict=True):
        if not isinstance(key, ast.Constant) or not isinstance(key.value, str) or key.value in result:
            raise ValueError("chave dinâmica ou repetida")
        result[key.value] = (key.lineno, value)
    return result


def inspect(source, links, modules):
    if links != modules:
        raise ValueError("caminhos Git e .gitmodules não coincidem")
    values = [
        node.value for node in ast.parse(source).body
        if isinstance(node, ast.Assign) and any(
            isinstance(target, ast.Name) and target.id == "deps" for target in node.targets
        )
    ]
    if len(values) != 1:
        raise ValueError("esperada uma declaração de deps")
    entries = []
    inventory = set()
    for key, (line, value) in sorted(literal_mapping(values[0]).items()):
        path = key.removeprefix("src/")
        if path == key or any(part in {"", ".", ".."} for part in path.split("/")) or "\\" in path:
            raise ValueError(f"caminho fora do inventário src: {key}")
        split = literal_mapping(value) if isinstance(value, ast.Dict) else {}

        def field(name):
            if name not in split:
                return None
            node = split[name][1]
            return node.value if isinstance(node, ast.Constant) and isinstance(node.value, str) else "<expressão>"

        kind = field("dep_type")
        if path in links:
            if kind not in (None, "git"):
                raise ValueError(f"declaração não Git sob gitlink: {path}")
            kind = "git"
        elif kind not in ("cipd", "gcs"):
            raise ValueError(f"artefato sem tipo declarado: {path}")
        inventory.add(path)
        entries.append({"path": path, "kind": kind, "line": line, "condition": field("condition")})
    if not links <= inventory:
        raise ValueError("Gitlink sem declaração em deps")
    return {"gitlinks": len(links),
            "artifacts": dict(Counter(e["kind"] for e in entries if e["kind"] != "git")),
            "paths": entries}


def main():
    p = argparse.ArgumentParser(description=__doc__)
    p.add_argument("checkout", type=Path)
    p.add_argument("--commit", required=True, help="Hash completo do commit esperado")
    args = p.parse_args()

    def git(*arguments):
        return subprocess.check_output(["git", "-C", str(args.checkout), *arguments])

    if not re.fullmatch(r"[0-9a-f]{40}", args.commit):
        p.error("commit deve ser o SHA completo em minúsculas")
    if git("rev-parse", "HEAD").decode().strip() != args.commit:
        p.error("HEAD do checkout não corresponde à revisão")
    rows = git("ls-tree", "-rz", args.commit).split(b"\0")
    links = {row.split(b"\t", 1)[1].decode() for row in rows if row.startswith(b"160000 ")}
    config = git("config", "--null", "--blob", f"{args.commit}:.gitmodules",
                 "--get-regexp", r"^submodule\..*\.path$").split(b"\0")
    paths = [row.split(b"\n", 1)[1].decode() for row in config if row]
    if len(paths) != len(set(paths)):
        p.error(".gitmodules contém caminhos repetidos")
    report = inspect(git("show", f"{args.commit}:DEPS").decode(), links, set(paths))
    print(json.dumps({"commit": args.commit, "scope": "static_top_level_not_effective",
                      **report}, ensure_ascii=False, indent=2, sort_keys=True))


if __name__ == "__main__":
    main()
