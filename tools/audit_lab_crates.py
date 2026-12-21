"""Check published crate archives against the lab lock, without extraction or network."""
import argparse
from collections import Counter
from dataclasses import dataclass
import hashlib
from pathlib import Path, PurePosixPath
import re
import tarfile
import tomllib

_CRATES_IO = "registry+https://github.com/rust-lang/crates.io-index"
_NOTICE = re.compile(
    r"(LICENSE|LICENCE|COPYING|COPYRIGHT|NOTICE|UNLICENSE)(?:[-_][A-Za-z0-9+-]+)*(?:\.(?:txt|md|rst|mit|apache|bsd|unicode))?",
    re.IGNORECASE,
)


@dataclass(frozen=True)
class Evidence:
    package: str
    license: str
    notice: bool


def audit(lock: Path, dirs: list[Path]) -> list[Evidence]:
    packages = tomllib.loads(lock.read_text(encoding="utf-8"))["package"]
    rows = []
    for entry in packages:
        source = entry.get("source")
        if not source:
            continue
        if source != _CRATES_IO:
            raise ValueError(f"origem não coberta: {source}")
        package = f"{entry['name']}-{entry['version']}"
        if not re.fullmatch(r"[A-Za-z0-9_.+\-]+", package):
            raise ValueError(f"nome de pacote inválido: {package}")
        archives = [root / f"{package}.crate" for root in dirs]
        archives = [path for path in archives if path.is_file()]
        if not archives:
            raise ValueError(f"pacote ausente: {package}")
        for path in archives:
            with path.open("rb") as handle:
                digest = hashlib.file_digest(handle, "sha256").hexdigest()
            if digest == entry["checksum"]:
                break
        else:
            raise ValueError(f"checksum não confere: {package}")
        with tarfile.open(path, "r:gz") as tar:
            archive_members = tar.getmembers()
            matches = [member for member in archive_members if member.name == f"{package}/Cargo.toml"]
            if len(matches) != 1 or not matches[0].isfile():
                raise ValueError(f"esperado um manifesto regular único: {package}")
            with tar.extractfile(matches[0]) as manifest:
                declaration = tomllib.loads(manifest.read().decode("utf-8"))["package"]
            if (declaration.get("name"), declaration.get("version")) != (entry["name"], entry["version"]):
                raise ValueError(f"identidade do manifesto não confere: {package}")
            expression = declaration.get("license")
            license_file = declaration.get("license-file")
            if not expression and not license_file:
                raise ValueError(f"sem declaração de licença: {package}")
            members = [
                member for member in archive_members
                if member.isfile() and member.name.startswith(f"{package}/")
            ]
            if license_file:
                relative = PurePosixPath(license_file)
                if relative.is_absolute() or not relative.parts or ".." in relative.parts or "\\" in license_file:
                    raise ValueError(f"license-file não é caminho relativo válido: {package}")
                expected = f"{package}/{relative}"
                if not any(member.name == expected for member in members):
                    raise ValueError(f"license-file ausente no pacote: {package}")
            notice = bool(license_file) or any(
                _NOTICE.fullmatch(PurePosixPath(member.name).name)
                for member in members
            )
        rows.append(Evidence(package, expression or f"license-file: {license_file}", notice))
    if not rows:
        raise ValueError("nenhum pacote de registro para auditar")
    return rows


def main() -> int:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--lock", type=Path, default=Path("experiments/js/Cargo.lock"))
    parser.add_argument("--cache", type=Path, action="append", required=True,
                        help="Pasta com os .crate; repita para outras pastas.")
    args = parser.parse_args()
    try:
        rows = audit(args.lock, args.cache)
    except (ValueError, OSError, tarfile.TarError, KeyError) as exc:
        parser.exit(1, f"Auditoria indisponível: {exc}\n")
    print(f"{len(rows)} arquivos com checksum e declaração conferidos.")
    for expression, count in sorted(Counter(r.license for r in rows).items()):
        print(f"{count:3}  {expression}")
    print("Sem arquivo de aviso reconhecido:", ", ".join(r.package for r in rows if not r.notice) or "nenhum")
    print("Triagem dos arquivos publicados; não é o inventário de uma distribuição.")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
