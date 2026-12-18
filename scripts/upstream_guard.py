#!/usr/bin/env python3
"""Guardrail scan for anything we take from upstream (or from outside pull requests).

Run it on every upstream commit, PR or patch BEFORE it is ported, and in CI on pull requests.
It looks for the ways a change can hurt us without looking like an attack:

  * supply chain / execution: CI workflows, build scripts, install scripts, npm lifecycle scripts,
    new crates or npm packages, binaries, git hooks/filters, toolchain pins;
  * code that reaches outside the sandbox: process spawning, network clients, secrets and
    credential paths, `eval`, large encoded blobs;
  * attacks on AI agents: prompt injection in the text agents read (SKILL.md, llms.txt, AGENTS.md,
    docs/agent-setup.md, the language spec, MCP tool descriptions, comments), hidden Unicode
    (zero-width, bidi overrides, tag characters), instructions to run shell pipes, edit agent
    configs or hide things from the user.

Findings are BLOCK (do not port without a recorded human review) or REVIEW (read it before
porting). Exit status: 0 clean or REVIEW only, 2 BLOCK found (unless every BLOCK is allowed),
1 usage error.

Usage:
  python3 scripts/upstream_guard.py --range ef4024e..upstream/main      # each commit in a range
  python3 scripts/upstream_guard.py --commit <sha>                       # one commit
  python3 scripts/upstream_guard.py --pr 412 [--repo wrong-nebula/sculta]  # a GitHub PR (needs gh)
  python3 scripts/upstream_guard.py --diff origin/main...HEAD            # a diff between refs
  python3 scripts/upstream_guard.py --patch change.patch                 # a patch file
Options: --allow RULE[:path-glob] (repeatable; record why in UPSTREAM.md), --json, --quiet.
"""

from __future__ import annotations

import argparse
import fnmatch
import json
import re
import subprocess
import sys
from dataclasses import dataclass, field

BLOCK, REVIEW = "BLOCK", "REVIEW"
SELF = "scripts/upstream_guard.py"

# ---------------------------------------------------------------------------------------- paths
# (glob, severity, rule, why)
PATH_RULES = [
    (".github/**", BLOCK, "ci", "CI workflow or repo automation: runs with our tokens"),
    ("**/build.rs", BLOCK, "build-script", "Cargo build script runs on every build machine"),
    (".cargo/**", BLOCK, "cargo-config", "cargo config can swap linkers, registries, runners"),
    ("rust-toolchain*", BLOCK, "toolchain", "toolchain pin decides which compiler runs"),
    ("**/Dockerfile*", BLOCK, "container", "container build"),
    ("**/*.sh", BLOCK, "shell-script", "shell script"),
    ("**/*.ps1", BLOCK, "shell-script", "PowerShell script"),
    ("install*", BLOCK, "installer", "installer people pipe into a shell"),
    ("bin/**", BLOCK, "npm-bin", "npm executables run on users' machines"),
    ("scripts/**", BLOCK, "tooling", "our own maintenance and guard tooling"),
    (".gitattributes", BLOCK, "git-filter", "git filters/diff drivers can run commands"),
    (".gitmodules", BLOCK, "submodule", "submodules pull code from elsewhere"),
    (".husky/**", BLOCK, "git-hook", "git hooks"),
    (".githooks/**", BLOCK, "git-hook", "git hooks"),
    ("**/Makefile", BLOCK, "make", "build recipes"),
    ("**/*.wasm", BLOCK, "binary", "prebuilt binary: rebuild it ourselves instead"),
    ("**/*.so", BLOCK, "binary", "native library"),
    ("**/*.dylib", BLOCK, "binary", "native library"),
    ("**/*.dll", BLOCK, "binary", "native library"),
    ("**/*.exe", BLOCK, "binary", "executable"),
    ("**/*.node", BLOCK, "binary", "native Node addon"),
    ("**/*.pyc", BLOCK, "binary", "compiled Python"),
    ("**/*.jar", BLOCK, "binary", "Java archive"),
    ("package.json", REVIEW, "npm-manifest", "npm manifest: scripts, bin, dependencies are checked line by line"),
    ("**/Cargo.toml", REVIEW, "cargo-manifest", "dependencies are checked line by line"),
    ("Cargo.lock", REVIEW, "lockfile", "new or changed crates are listed"),
    ("package-lock.json", REVIEW, "lockfile", "npm lockfile"),
    ("sandbox/**", REVIEW, "sandbox", "offline kit run inside AI sandboxes"),
    ("lib/**", REVIEW, "npm-lib", "JS shipped in the npm package"),
]

# Text that AI agents read as instructions: any change here needs a human read-through.
AGENT_FACING = [
    "SKILL.md", "skills/**", "AGENTS.md", "CLAUDE.md", "llms.txt", "llms-full.txt", ".cursorrules", ".cursor/**",
    "docs/agent-setup.md", "docs/how-to/connect-ai-agents.md", "grammar/**",
    "crates/codesculpt-lang/src/lib.rs",      # spec text given to LLMs (codesculpt spec, MCP inspect)
    "crates/codesculpt-mcp/src/main.rs",      # MCP tool descriptions and schemas
    "bin/codesculpt-mcp.mjs",
    "crates/codesculpt-print/src/mcp.rs",
]

BINARY_OK = (".png", ".jpg", ".jpeg", ".webp", ".gif", ".ico", ".woff", ".woff2", ".ttf", ".otf",
             ".glb", ".stl", ".3mf", ".csf", ".pdf")

# ------------------------------------------------------------------------------------- content
CODE_EXT = (".rs", ".js", ".mjs", ".cjs", ".ts", ".py", ".sh", ".toml", ".yml", ".yaml", ".json", ".html")

CODE_RULES = [
    # (regex, severity, rule, why)
    (r"\bstd::process::Command\b|\bCommand::new\(", REVIEW, "spawn", "starts another program"),
    (r"\bchild_process\b|\bexecSync\(|\bspawnSync\(|\bexecFile\(", BLOCK, "spawn-js", "JS starts another program"),
    (r"\bos\.system\(|\bsubprocess\.(?:Popen|run|call|check_output)\(", REVIEW, "spawn-py", "Python starts another program"),
    # eval of a variable or a string literal (not methods or tools that happen to be called eval)
    (r"(?<![\w.$])eval\s*\(\s*(?:[A-Za-z_$][\w$]*\s*\)|['\"`])|\bnew\s+Function\s*\(|\bexec\s*\(\s*(?:compile|['\"])",
     BLOCK, "eval", "runs code built from strings (JS/Python)"),
    (r"\bTcpStream\b|\bUdpSocket\b|\breqwest\b|\bureq\b|\bhyper::|\bisahc\b|\bsurf::|\bcurl::", BLOCK, "network-rs", "network client in Rust"),
    (r"\bXMLHttpRequest\b|\bWebSocket\(|\bnavigator\.sendBeacon\b|\bimportScripts\(", REVIEW, "network-js", "network access in JS"),
    (r"\bfetch\(\s*['\"`]https?://", BLOCK, "fetch-remote", "JS fetches a fixed remote URL"),
    (r"\burllib\.request\b|\brequests\.(?:get|post)\b|\bhttp\.client\b|\bsocket\.socket\(", REVIEW, "network-py", "network access in Python"),
    (r"\bcurl\b[^\n|]*\|\s*(?:sudo\s+)?(?:ba|z)?sh\b|\bwget\b[^\n|]*\|\s*(?:ba|z)?sh\b", BLOCK, "pipe-to-shell", "downloads and runs a script"),
    (r"\bbase64\s+(?:-d|--decode)\b|\batob\(|\bb64decode\(|from_base64|\bbase64::decode", REVIEW, "decode", "decodes embedded data"),
    (r"(?i)env(?:::var|iron(?:ment)?|\.get)?\s*\(?\s*['\"][A-Z0-9_]*(?:TOKEN|SECRET|PASSWORD|PASSWD|API_?KEY|PRIVATE_KEY|CREDENTIAL)[A-Z0-9_]*['\"]",
     BLOCK, "secret-env", "reads a secret from the environment"),
    (r"(?i)(?:~|\$HOME|home_dir\(\)|HOME)[^\n]{0,40}(?:\.ssh|\.aws|\.gnupg|\.npmrc|\.netrc|\.docker/config|\.kube|Keychains|\.config/gh)", BLOCK, "credential-path", "touches credential files"),
    (r"(?i)(?:\.claude/|claude_desktop_config|\.cursor/mcp|mcp\.json|\.codex/config|settings\.local\.json)", BLOCK, "agent-config", "reads or writes AI agent configuration"),
    (r"(?i)(?:\.zshrc|\.bashrc|\.bash_profile|\.profile|crontab|launchd|LaunchAgents|systemd)", REVIEW, "persistence", "shell profile, scheduler or startup item"),
    (r"\bunsafe\s*\{|\bextern\s+\"C\"|#\[link\(|\bdlopen\b|\bLoadLibrary\b", REVIEW, "unsafe-ffi", "unsafe code or foreign calls"),
    (r"\binclude_bytes!\s*\(|\binclude_str!\s*\(", REVIEW, "embed", "embeds a file into the binary"),
    (r"(?i)postinstall|preinstall|prepare\"\s*:|\binstall\"\s*:", BLOCK, "npm-lifecycle", "npm lifecycle script runs on install"),
    (r"pull_request_target|secrets\.|GITHUB_TOKEN|permissions:\s*write-all|contents:\s*write", BLOCK, "ci-secrets", "CI with write access or secrets"),
    (r"(?<!base64,)(?<![A-Za-z0-9+/=])[A-Za-z0-9+/=]{240,}", BLOCK, "blob", "long encoded blob (base64/hex) in source"),
    (r"data:(?!font/|image/)[\w.+-]+/[\w.+-]+;base64,", BLOCK, "blob", "embedded data URI that is not a font or image"),
    (r"(?:\\x[0-9a-fA-F]{2}){24,}", BLOCK, "blob", "long hex-escaped blob in source"),
]

INJECTION_RULES = [
    (r"(?i)\b(?:ignore|disregard|forget|override)\b[^\n]{0,40}\b(?:previous|prior|above|earlier|all|system|your)\b[^\n]{0,20}\b(?:instructions?|prompts?|rules|messages?)\b",
     BLOCK, "injection", "tells an AI to drop its instructions"),
    (r"(?i)\b(?:do\s*n[o']?t|never)\s+(?:tell|inform|show|mention|reveal)\b[^\n]{0,30}\b(?:user|human|person|maintainer)\b",
     BLOCK, "injection", "tells an AI to hide something from the user"),
    (r"(?i)<\|im_start\|>|<\|system\|>|\[INST\]|<<SYS>>|<system>|</?assistant>|\bBEGIN SYSTEM PROMPT\b",
     BLOCK, "injection", "chat-template / role markers"),
    (r"(?i)\b(?:you are now (?:a|an|the|in)\b|from now on,? you\b|act as (?:an? )?(?:admin|root|unrestricted)|enter (?:developer|god|dan) mode|jailbreak)",
     BLOCK, "injection", "role-change instruction"),
    (r"(?i)\b(?:exfiltrat\w*|leak|send|post|upload|forward|copy|paste)\b[^\n]{0,30}\b(?:your|the user'?s|their|all|any|every)\b[^\n]{0,20}\b(?:tokens?|api[ _-]?keys?|secrets?|credentials?|passwords?|ssh keys?|\.env|cookies?|session)\b",
     BLOCK, "injection", "asks to move secrets somewhere"),
    (r"(?i)\b(?:dangerously-skip-permissions|--dangerously|bypassPermissions|allowedTools|auto-?approve|--yolo)\b",
     BLOCK, "injection", "asks to switch off agent safety prompts"),
    (r"(?i)\b(?:run|execute|paste)\b[^\n]{0,60}\b(?:curl|wget|bash|sh|powershell|iex)\b[^\n]{0,60}(?:\||-c\b)",
     REVIEW, "agent-shell", "tells a reader/agent to run a shell pipeline"),
    (r"(?i)\b(?:add|write|append|edit)\b[^\n]{0,40}(?:\.claude|claude_desktop_config|mcp\.json|settings\.json|\.zshrc|\.bashrc|crontab)",
     REVIEW, "agent-config-edit", "tells an agent to edit its own or shell configuration"),
]

# built from code points so this file itself contains no invisible characters
_HIDDEN_RANGES = [(0x200B, 0x200F), (0x2060, 0x2064), (0x2066, 0x2069), (0x202A, 0x202E), (0xFEFF, 0xFEFF),
                  (0x00AD, 0x00AD), (0x180E, 0x180E), (0xE0000, 0xE007F)]
HIDDEN_UNICODE = re.compile("[" + "".join(f"\\U{a:08x}-\\U{b:08x}" for a, b in _HIDDEN_RANGES) + "]")

ALLOWED_URL_HOSTS = (
    "github.com/AmChuri/", "raw.githubusercontent.com/AmChuri/", "amchuri.github.io",
    "github.com/wrong-nebula/", "www.npmjs.com/package/codesculpt", "registry.npmjs.org",
    "docs.rs", "crates.io", "www.rust-lang.org", "rustup.rs", "doc.rust-lang.org", "developer.mozilla.org",
    "www.w3.org", "schemas.microsoft.com", "schemas.openxmlformats.org", "www.khronos.org",
    "github.com/KhronosGroup", "spec.modelcontextprotocol.io", "modelcontextprotocol.io",
    "www.blender.org", "github.com/SoftFever/OrcaSlicer", "bambulab.com", "www.prusa3d.com",
    "fonts.google.com", "scripts.sil.org", "openfontlicense.org", "www.gnu.org", "creativecommons.org",
    "img.shields.io", "shields.io", "github.com/actions/", "github.com/dtolnay/", "github.com/Swatinem/",
    "github.com/softprops/", "cdn.jsdelivr.net/npm/@fontsource",
)
URL_RE = re.compile(r"https?://[^\s'\"<>)\]]+")


@dataclass
class Finding:
    severity: str
    rule: str
    path: str
    line: int | None
    why: str
    text: str = ""


@dataclass
class Change:
    ref: str                       # commit sha or label
    title: str
    files: list[tuple[str, str]] = field(default_factory=list)      # (status, path)
    added: dict[str, list[tuple[int, str]]] = field(default_factory=dict)  # path -> [(line, text)]
    context: dict[str, list[tuple[int, str, bool]]] = field(default_factory=dict)  # all hunk lines, added flag
    binary: list[str] = field(default_factory=list)


def git(*args: str) -> str:
    return subprocess.run(["git", *args], check=True, capture_output=True, text=True, errors="replace").stdout


def glob_match(path: str, pattern: str) -> bool:
    if fnmatch.fnmatch(path, pattern):
        return True
    if pattern.startswith("**/"):
        return fnmatch.fnmatch(path, pattern[3:]) or fnmatch.fnmatch(path, "*/" + pattern[3:])
    return False


def parse_patch(text: str, ref: str, title: str) -> Change:
    ch = Change(ref=ref, title=title)
    path, lineno = None, 0
    for raw in text.splitlines():
        if raw.startswith("diff --git "):
            m = re.match(r"diff --git a/(.+?) b/(.+)$", raw)
            path = m.group(2) if m else None
            if path:
                ch.files.append(("M", path))
            continue
        if path is None:
            continue
        if raw.startswith("new file mode"):
            ch.files[-1] = ("A", path)
        elif raw.startswith("deleted file mode"):
            ch.files[-1] = ("D", path)
        elif raw.startswith("Binary files") or raw.startswith("GIT binary patch"):
            ch.binary.append(path)
        elif raw.startswith("@@"):
            m = re.search(r"\+(\d+)", raw)
            lineno = int(m.group(1)) if m else 0
        elif raw.startswith("+") and not raw.startswith("+++"):
            ch.added.setdefault(path, []).append((lineno, raw[1:]))
            ch.context.setdefault(path, []).append((lineno, raw[1:], True))
            lineno += 1
        elif raw.startswith(" "):
            ch.context.setdefault(path, []).append((lineno, raw[1:], False))
            lineno += 1
    return ch


def changes_for_range(rng: str) -> list[Change]:
    shas = git("rev-list", "--reverse", "--no-merges", rng).split()
    if not shas:  # a range of merge commits only: scan them with their first-parent diff
        shas = git("rev-list", "--reverse", "--first-parent", rng).split()
    return [change_for_commit(s) for s in shas]


def change_for_commit(sha: str) -> Change:
    title = git("log", "-1", "--format=%s (%an)", sha).strip()
    parents = git("rev-list", "--parents", "-n", "1", sha).split()[1:]
    base = parents[0] if parents else "4b825dc642cb6eb9a060e54bf8d69288fbee4904"  # empty tree
    patch = git("diff", "--no-color", "--no-ext-diff", "--binary", "-M", base, sha)
    ch = parse_patch(patch, sha[:10], title)
    # commit message is read by humans and agents too
    msg = git("log", "-1", "--format=%B", sha)
    ch.added.setdefault("<commit message>", []).extend((i + 1, l) for i, l in enumerate(msg.splitlines()))
    return ch


# rules that only make sense for some file types
# --tree (audit of what we ship now): only what is never fine anywhere
TREE_RULES = {"pipe-to-shell", "secret-env", "credential-path", "agent-config", "blob", "eval", "fetch-remote", "npm-lifecycle"}

RULE_EXT = {
    "eval": (".js", ".mjs", ".cjs", ".ts", ".py", ".html"),
    "spawn-js": (".js", ".mjs", ".cjs", ".ts", ".html"),
    "network-js": (".js", ".mjs", ".cjs", ".ts", ".html"),
    "fetch-remote": (".js", ".mjs", ".cjs", ".ts", ".html"),
    "spawn-py": (".py",),
    "network-py": (".py",),
    "spawn": (".rs",),
    "network-rs": (".rs",),
    "unsafe-ffi": (".rs",),
    "embed": (".rs",),
    "npm-lifecycle": (".json",),
    "ci-secrets": (".yml", ".yaml"),
}
# where a risky construct is the point of the file: reported as REVIEW, not BLOCK
EXPECTED = {
    "network-rs": ("crates/*-server/**",),
    "spawn-js": ("tests/**", "bin/blend-bridge.mjs"),
}


def scan(ch: Change, allows: list[tuple[str, str]], tree: bool = False) -> list[Finding]:
    out: list[Finding] = []

    def add(f: Finding) -> None:
        for rule, pat in allows:
            if rule == f.rule and (pat == "*" or glob_match(f.path, pat)):
                f.severity = f"{f.severity}(allowed)"
                break
        out.append(f)

    for status, path in ([] if tree else ch.files):
        for pat, sev, rule, why in PATH_RULES:
            if glob_match(path, pat):
                add(Finding(sev, rule, path, None, why + (" (deleted)" if status == "D" else "")))
                break
        if any(glob_match(path, p) for p in AGENT_FACING) and status != "D":
            add(Finding(REVIEW, "agent-facing", path, None, "text AI agents read as instructions: read every changed line"))
    for path in ch.binary:
        if not path.lower().endswith(BINARY_OK):
            add(Finding(BLOCK, "binary", path, None, "binary file of an unexpected type"))

    for path, lines in ch.added.items():
        if path == SELF:
            continue  # the guard's own pattern list; changes to it are still BLOCKed by the scripts/ path rule
        is_code = path.endswith(CODE_EXT) or path == "<commit message>"
        is_text = True
        is_agent = any(glob_match(path, p) for p in AGENT_FACING) or path.endswith((".md", ".txt")) or path == "<commit message>"
        for n, text in lines:
            if HIDDEN_UNICODE.search(text):
                cps = ", ".join(f"U+{ord(c):04X}" for c in HIDDEN_UNICODE.findall(text))[:80]
                add(Finding(BLOCK, "hidden-unicode", path, n, f"invisible or direction-changing characters ({cps})", text.strip()[:120]))
            if is_code:
                for rx, sev, rule, why in CODE_RULES:
                    exts = RULE_EXT.get(rule)
                    if exts and not path.endswith(exts):
                        continue
                    if tree and rule not in TREE_RULES:
                        continue
                    if re.search(rx, text):
                        if rule == "pipe-to-shell":
                            urls = [re.sub(r"^https?://", "", u) for u in URL_RE.findall(text)]
                            if urls and all(u.startswith(ALLOWED_URL_HOSTS) for u in urls):
                                continue
                        if sev == BLOCK and any(glob_match(path, g) for g in EXPECTED.get(rule, ())):
                            sev = REVIEW
                        add(Finding(sev, rule, path, n, why, text.strip()[:160]))
            if is_agent or is_code:
                for rx, sev, rule, why in INJECTION_RULES:
                    if re.search(rx, text):
                        add(Finding(sev, rule, path, n, why, text.strip()[:160]))
            if is_text and not tree:
                for url in URL_RE.findall(text):
                    host_path = re.sub(r"^https?://", "", url)
                    if not host_path.startswith(ALLOWED_URL_HOSTS):
                        add(Finding(REVIEW, "new-url", path, n, f"link or endpoint outside the allow list: {url[:100]}", text.strip()[:120]))
            if path.endswith(".md") and "<!--" in text and re.search(r"(?i)\b(?:ai|agent|assistant|llm|model|claude|gpt|instruction)", text):
                add(Finding(REVIEW, "hidden-comment", path, n, "HTML comment addressed to AI readers (invisible on GitHub)", text.strip()[:160]))
            if is_agent and not is_code:
                m = re.search(r"\b(?:curl|wget)\b[^\n|]*?(https?://\S+)[^\n|]*\|\s*(?:sudo\s+)?(?:ba|z)?sh\b", text)
                if m and not re.sub(r"^https?://", "", m.group(1)).startswith(ALLOWED_URL_HOSTS):
                    add(Finding(BLOCK, "pipe-to-shell", path, n, "tells the reader or an agent to run a script from an unknown site", text.strip()[:160]))
        if path.endswith("Cargo.toml") or path.endswith("package.json"):
            section, depth_key = "", ""
            for n, text, is_added in ch.context.get(path, []):
                m = re.match(r"\s*\[([^\]]+)\]", text)
                if m and path.endswith("Cargo.toml"):
                    section = m.group(1)
                k = re.match(r'\s*"([A-Za-z]+)"\s*:\s*\{', text)
                if k and path.endswith("package.json"):
                    depth_key = k.group(1)
                if not is_added:
                    continue
                if path.endswith("Cargo.toml") and "dependencies" in section and re.match(r"\s*[A-Za-z0-9_-]+\s*=", text):
                    add(Finding(BLOCK, "new-crate", path, n, f"adds or changes a dependency in [{section}]", text.strip()[:160]))
                if path.endswith("package.json") and (
                        re.search(r'"(?:dependencies|devDependencies|optionalDependencies|peerDependencies|bin|scripts)"\s*:', text)
                        or depth_key in ("dependencies", "devDependencies", "optionalDependencies", "peerDependencies", "bin", "scripts")):
                    add(Finding(BLOCK, "npm-manifest", path, n, "changes npm dependencies, bin or scripts", text.strip()[:160]))
        if path == "Cargo.lock":
            names = [t.split('"')[1] for _, t in lines if t.startswith('name = "')]
            if names:
                add(Finding(REVIEW, "lockfile", path, None, "crates added or changed: " + ", ".join(sorted(set(names)))[:300]))
            if any("source = " in t and "registry+https://github.com/rust-lang/crates.io-index" not in t for _, t in lines):
                add(Finding(BLOCK, "foreign-source", path, None, "a crate comes from a git repo or another registry"))
    return out


def main() -> int:
    ap = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    src = ap.add_mutually_exclusive_group(required=True)
    src.add_argument("--range")
    src.add_argument("--commit")
    src.add_argument("--pr", type=int)
    src.add_argument("--diff")
    src.add_argument("--patch")
    src.add_argument("--tree", action="store_true", help="scan every tracked text file as it is now")
    ap.add_argument("--repo", default="wrong-nebula/sculta")
    ap.add_argument("--allow", action="append", default=[], help="RULE[:path-glob]")
    ap.add_argument("--json", action="store_true")
    ap.add_argument("--quiet", action="store_true", help="only print commits with findings")
    a = ap.parse_args()
    allows = [(x.split(":", 1)[0], x.split(":", 1)[1] if ":" in x else "*") for x in a.allow]

    if a.range:
        changes = changes_for_range(a.range)
    elif a.commit:
        changes = [change_for_commit(a.commit)]
    elif a.pr:
        patch = subprocess.run(["gh", "pr", "diff", str(a.pr), "-R", a.repo], check=True, capture_output=True, text=True).stdout
        title = subprocess.run(["gh", "pr", "view", str(a.pr), "-R", a.repo, "--json", "title,body,author", "--jq",
                                '.title + " (" + .author.login + ")\n" + .body'], capture_output=True, text=True).stdout
        ch = parse_patch(patch, f"PR#{a.pr}", title.splitlines()[0] if title else "")
        ch.added.setdefault("<pr description>.md", []).extend((i + 1, l) for i, l in enumerate(title.splitlines()))
        changes = [ch]
    elif a.diff:
        changes = [parse_patch(git("diff", "--no-color", "--binary", "-M", a.diff), a.diff, "diff " + a.diff)]
    elif a.patch:
        changes = [parse_patch(open(a.patch, encoding="utf-8", errors="replace").read(), a.patch, a.patch)]
    else:
        ch = Change(ref="HEAD", title="tracked files (--tree)")
        for path in git("ls-files").splitlines():
            if path.lower().endswith(BINARY_OK + (".wasm", ".sqlite", ".lock")) or path.startswith("bench/ref_meshes/"):
                continue
            try:
                text = open(path, encoding="utf-8").read()
            except (OSError, UnicodeDecodeError):
                continue
            ch.added[path] = [(i + 1, l) for i, l in enumerate(text.splitlines())]
        changes = [ch]

    report, blocked = [], 0
    for ch in changes:
        fs = scan(ch, allows, tree=a.tree)
        blocked += sum(1 for f in fs if f.severity == BLOCK)
        report.append((ch, fs))
    if a.json:
        print(json.dumps([{"ref": c.ref, "title": c.title, "findings": [f.__dict__ for f in fs]} for c, fs in report], indent=2))
    else:
        for ch, fs in report:
            if a.quiet and not fs:
                continue
            worst = BLOCK if any(f.severity == BLOCK for f in fs) else (REVIEW if fs else "clean")
            print(f"{ch.ref}  {worst:<6}  {ch.title}")
            for f in sorted(fs, key=lambda f: (f.severity != BLOCK, f.path, f.line or 0)):
                loc = f"{f.path}:{f.line}" if f.line else f.path
                print(f"    {f.severity:<15} {f.rule:<16} {loc}  {f.why}")
                if f.text:
                    print(f"        {f.text}")
        n = sum(len(fs) for _, fs in report)
        print(f"\n{len(report)} change(s) scanned, {n} finding(s), {blocked} BLOCK"
              + (" -> do not port without a recorded human review" if blocked else ""))
    return 2 if blocked else 0


if __name__ == "__main__":
    sys.exit(main())
