"""Writes THIRD-PARTY-LICENSES.md: the licence texts of every crate that goes into the Windows build.

    python tools/gen_licenses.py            # needs cargo and the crates already downloaded (cargo fetch)

It follows the normal (not dev, not build-script) dependencies of this package for the Windows target, reads
the licence files that ship in each crate, and groups identical texts so the file stays readable. Crates that
ship no licence file are listed with their declared licence expression and their repository, and the script
says so on stderr so a person can look at them.
"""
import hashlib
import json
import subprocess
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
TARGET = "x86_64-pc-windows-msvc"
FILE_PREFIXES = ("license", "licence", "copying", "notice", "unlicense", "copyright")
# Licences that need no second look; anything else is flagged in the report.
ROUTINE = ("MIT", "Apache-2.0", "BSD-2-Clause", "BSD-3-Clause", "ISC", "Zlib", "Unicode-3.0", "Unicode-DFS-2016",
           "0BSD", "CC0-1.0", "MIT-0", "Unlicense", "MPL-2.0", "BSL-1.0", "Apache-2.0 WITH LLVM-exception")

MIT_TEXT = """Permission is hereby granted, free of charge, to any person obtaining a copy of this software and associated documentation files (the "Software"), to deal in the Software without restriction, including without limitation the rights to use, copy, modify, merge, publish, distribute, sublicense, and/or sell copies of the Software, and to permit persons to whom the Software is furnished to do so, subject to the following conditions:

The above copyright notice and this permission notice shall be included in all copies or substantial portions of the Software.

THE SOFTWARE IS PROVIDED "AS IS", WITHOUT WARRANTY OF ANY KIND, EXPRESS OR IMPLIED, INCLUDING BUT NOT LIMITED TO THE WARRANTIES OF MERCHANTABILITY, FITNESS FOR A PARTICULAR PURPOSE AND NONINFRINGEMENT. IN NO EVENT SHALL THE AUTHORS OR COPYRIGHT HOLDERS BE LIABLE FOR ANY CLAIM, DAMAGES OR OTHER LIABILITY, WHETHER IN AN ACTION OF CONTRACT, TORT OR OTHERWISE, ARISING FROM, OUT OF OR IN CONNECTION WITH THE SOFTWARE OR THE USE OR OTHER DEALINGS IN THE SOFTWARE."""

BSD3_TEXT = """Redistribution and use in source and binary forms, with or without modification, are permitted provided that the following conditions are met:

1. Redistributions of source code must retain the above copyright notice, this list of conditions and the following disclaimer.

2. Redistributions in binary form must reproduce the above copyright notice, this list of conditions and the following disclaimer in the documentation and/or other materials provided with the distribution.

3. Neither the name of the copyright holder nor the names of its contributors may be used to endorse or promote products derived from this software without specific prior written permission.

THIS SOFTWARE IS PROVIDED BY THE COPYRIGHT HOLDERS AND CONTRIBUTORS "AS IS" AND ANY EXPRESS OR IMPLIED WARRANTIES, INCLUDING, BUT NOT LIMITED TO, THE IMPLIED WARRANTIES OF MERCHANTABILITY AND FITNESS FOR A PARTICULAR PURPOSE ARE DISCLAIMED. IN NO EVENT SHALL THE COPYRIGHT HOLDER OR CONTRIBUTORS BE LIABLE FOR ANY DIRECT, INDIRECT, INCIDENTAL, SPECIAL, EXEMPLARY, OR CONSEQUENTIAL DAMAGES (INCLUDING, BUT NOT LIMITED TO, PROCUREMENT OF SUBSTITUTE GOODS OR SERVICES; LOSS OF USE, DATA, OR PROFITS; OR BUSINESS INTERRUPTION) HOWEVER CAUSED AND ON ANY THEORY OF LIABILITY, WHETHER IN CONTRACT, STRICT LIABILITY, OR TORT (INCLUDING NEGLIGENCE OR OTHERWISE) ARISING IN ANY WAY OUT OF THE USE OF THIS SOFTWARE, EVEN IF ADVISED OF THE POSSIBILITY OF SUCH DAMAGE."""


def holder(p):
    authors = ", ".join(a.split("<")[0].strip() for a in p.get("authors") or [])
    if authors:
        return authors
    repo = (p.get("repository") or "").rstrip("/")
    owner = repo.split("/")[-2] if repo.count("/") >= 4 else ""
    return f"{owner} ({repo})" if owner else "the authors"


def fallback_entry(p):
    lic = p.get("license") or ""
    head = f'#### {p["name"]} {p["version"]} — {lic}'
    note = ("This crate ships no licence file. The copyright holder below is taken from the crate's `Cargo.toml` "
            "(authors, or the owner of its repository when no author is declared); the year is not stated there.")
    if lic == "MIT":
        return [head, "", note, "", "```text", f"MIT License. Copyright (c) {holder(p)}", "", MIT_TEXT, "```", ""]
    if lic == "BSD-3-Clause":
        return [head, "", note, "", "```text", f"BSD 3-Clause License. Copyright (c) {holder(p)}", "", BSD3_TEXT, "```", ""]
    if lic == "MPL-2.0":
        return [head, "", "MPL-2.0; the licence text is the one included above for the other MPL-2.0 crates. Source: "
                + (p.get("repository") or ""), ""]
    return [head, "", f"Declared licence: {lic}. See {p.get('repository') or 'the crate repository'}.", ""]


def metadata():
    out = subprocess.run(
        ["cargo", "metadata", "--format-version", "1", "--filter-platform", TARGET, "--locked"],
        cwd=ROOT, capture_output=True, text=True, check=True, encoding="utf-8")
    return json.loads(out.stdout)


def runtime_packages(meta):
    pkgs = {p["id"]: p for p in meta["packages"]}
    nodes = {n["id"]: n for n in meta["resolve"]["nodes"]}
    root = meta["resolve"]["root"]
    seen, todo = set(), [root]
    while todo:
        cur = todo.pop()
        if cur in seen:
            continue
        seen.add(cur)
        for dep in nodes[cur]["deps"]:
            # kind None = a normal dependency; "build" and "dev" are not part of the shipped program.
            if any(k["kind"] is None for k in dep["dep_kinds"]):
                todo.append(dep["pkg"])
    seen.discard(root)
    return sorted((pkgs[i] for i in seen), key=lambda p: (p["name"], p["version"]))


def licence_files(pkg):
    folder = Path(pkg["manifest_path"]).parent
    found = []
    for f in sorted(folder.iterdir()):
        if f.is_file() and f.name.lower().startswith(FILE_PREFIXES):
            text = f.read_text(encoding="utf-8", errors="replace").strip()
            if text:
                found.append((f.name, text))
    return found


def routine(expr):
    parts = [p.strip(" ()") for chunk in (expr or "").replace("/", " OR ").split(" OR ") for p in chunk.split(" AND ")]
    return bool(parts) and all(p in ROUTINE for p in parts)


def main():
    meta = metadata()
    pkgs = runtime_packages(meta)
    groups = {}        # text hash -> (text, [pkg labels])
    no_file, odd = [], []
    for p in pkgs:
        label = f'{p["name"]} {p["version"]}'
        if not routine(p.get("license")):
            odd.append(f'{label}: {p.get("license")}')
        files = licence_files(p)
        if not files:
            no_file.append(p)
            continue
        for _, text in files:
            h = hashlib.sha256(text.encode("utf-8")).hexdigest()
            groups.setdefault(h, (text, []))[1].append(label)

    out = ["# Third-party licenses", "",
           "Basalt Launcher itself is MIT licensed (see `LICENSE`). It is built from the Rust crates below; "
           "each is used under the licence shown. Where a crate offers a choice (`MIT OR Apache-2.0`) either "
           "may be used. Four crates (`cssparser`, `selectors`, `dtoa-short`, `option-ext`) are MPL-2.0: their "
           "source is unmodified and available from the repositories listed, and the licence text is included "
           "below.", "",
           f"{len(pkgs)} crates, for the `{TARGET}` build.", "", "## Crates", ""]
    for p in pkgs:
        repo = p.get("repository") or p.get("homepage") or ""
        out.append(f'- **{p["name"]}** {p["version"]} — {p.get("license") or "see repository"}' + (f" — {repo}" if repo else ""))
    out += ["", "## Licence texts", ""]
    for n, (text, users) in enumerate(sorted(groups.values(), key=lambda g: g[1][0]), 1):
        out += [f"### {n}. Used by: {', '.join(users)}", "", "```text", text, "```", ""]
    if no_file:
        out += ["## Crates that ship no licence file", ""]
        for p in no_file:
            out += fallback_entry(p)
    (ROOT / "THIRD-PARTY-LICENSES.md").write_text("\n".join(out), encoding="utf-8", newline="\n")
    print(f"wrote THIRD-PARTY-LICENSES.md: {len(pkgs)} crates, {len(groups)} distinct licence texts", file=sys.stderr)
    if no_file:
        print(f"{len(no_file)} crates without a licence file: " + ", ".join(p["name"] for p in no_file), file=sys.stderr)
    if odd:
        print("NEEDS REVIEW (not a routine permissive licence):\n  " + "\n  ".join(odd), file=sys.stderr)


if __name__ == "__main__":
    main()
