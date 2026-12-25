#!/usr/bin/env python3
"""Build the CodeSculpt website (GitHub Pages) into site/_site.

Python standard library only: no Rust, no npm, no network. It reads

  site/*.html              page templates; {{name}} placeholders are filled here
  site/static/             CSS, JavaScript (playground, viewer, docs), renders (site/make_renders.py)
  assets/brand/            tokens.css, OFL fonts, logo, banner.data.js (the sourced benchmark numbers)
  assets/brand/renders/    the six banner scripts (README, landing page), also playground examples
  examples/playground/     the other playground examples and the files they read
  examples/gallery/        the gallery scripts and gallery.json (site/make_gallery.py), some also playground examples
  assets/gallery/          the gallery renders, light and dark WebP (site/make_gallery.py)
  docs/**.md, CHANGELOG.md the docs, turned into HTML by the small Markdown converter below
  wasm/codesculpt.wasm, lib/edge.mjs   the npm WebAssembly build, which runs the playground
  site/compare.data.json   the Compare page's numbers and print checks (site/make_compare.py), renders in assets/compare/
  site/compare.capabilities.json   the Compare page's feature table, with the evidence for every Sculta cell
  llms.txt, SKILL.md, grammar/codesculpt_pipe.gbnf   the agent files, served next to the pages ("For agents")

and writes a static site with no third-party requests. Internal doc links and anchors are checked;
the output is scanned for local home-directory paths.

Usage:
  python3 site/build.py [--out DIR]          # default site/_site
  python3 -m http.server -d site/_site -b 127.0.0.1 8000

Rebuild the Compare page's data after a new benchmark run or binary (needs the codesculpt binary, cwebp and
OrcaSlicer; writes site/compare.data.json and assets/compare/*.webp, both committed):
  CODESCULPT_BIN=target/release/codesculpt python3 site/make_compare.py && python3 site/build.py
"""
from __future__ import annotations

import argparse
import base64
import html
import json
import posixpath
import re
import shutil
import sys
from pathlib import Path

HERE = Path(__file__).resolve().parent
ROOT = HERE.parent
GH = "https://github.com/AmChuri/codesculpt"
SITE_URL = "https://amchuri.github.io/codesculpt/"
BASE_PATH = "/codesculpt/"  # only the 404 page needs it (it is served at any depth)

# source, output slug, sidebar group, sidebar title
DOCS = [
    ("docs/tutorials/maker-quickstart.md", "maker-quickstart", "Start here", "Maker quickstart"),
    ("docs/how-to/print-and-share.md", "print-and-share", "Guides", "Print and share"),
    ("docs/how-to/make-a-customizable-model.md", "make-a-customizable-model", "Guides", "Customizable models"),
    ("docs/reference/maker.md", "maker", "Reference", "Maker toolkit"),
    ("docs/reference/language-and-formats.md", "language-and-formats", "Reference", "Language and formats"),
    ("docs/reference/cli.md", "cli", "Reference", "CLI"),
    ("docs/agent-setup.md", "agent-setup", "For agents", "Agent setup"),
    ("CHANGELOG.md", "changelog", "Project", "Changelog"),
]
DOC_BY_SRC = {d[0]: d for d in DOCS}

# Playground examples, in picker order: (group, id, label, script). The six banner scripts keep the
# ids of assets/brand/build.py CARDS (the landing page links to playground.html#ex=<id>); the rest
# live in examples/playground/. An id is also the share link (#ex=<id>) and the download name.
PG = "examples/playground/"
GAL = "examples/gallery/"
EXAMPLES = [
    ("Everyday prints", "nametag", "Name tag", "assets/brand/renders/nametag.sculpt"),
    ("Everyday prints", "lidbox", "Lidded box", "assets/brand/renders/lidbox.sculpt"),
    ("Everyday prints", "pot", "Textured pot", "assets/brand/renders/pot.sculpt"),
    ("Everyday prints", "lowpoly", "Low-poly tealight holder", PG + "lowpoly.sculpt"),
    ("Everyday prints", "phonestand", "Phone stand", PG + "phonestand.sculpt"),
    ("Everyday prints", "cableclip", "Cable clip", PG + "cableclip.sculpt"),
    ("Everyday prints", "honeycomb", "Honeycomb coaster", PG + "honeycomb.sculpt"),
    ("Everyday prints", "magnetbox", "Magnet-lid trinket box", PG + "magnetbox.sculpt"),
    # scripts with param(): the playground shows a control per param (sliders, choices, text)
    ("Customizable", "key-holder", "Key holder (text, pegs)", GAL + "home/key-holder.sculpt"),
    ("Customizable", "earbud-case", "Box with lid (size, fit)", GAL + "gadgets/earbud-case.sculpt"),
    ("Customizable", "pen-cup", "Ribbed pen cup", GAL + "desk/pen-cup.sculpt"),
    ("Customizable", "screw-tray", "Screw tray (rows, columns)", GAL + "workshop/screw-tray.sculpt"),
    ("Joints & fits", "joint", "Peg & hole joint", "assets/brand/renders/joint.sculpt"),
    ("Joints & fits", "fitgauge", "Fit test strip", PG + "fitgauge.sculpt"),
    ("Joints & fits", "dovetail", "Sliding dovetail", PG + "dovetail.sculpt"),
    ("Text & art", "plaque", "3-colour plaque", "assets/brand/renders/plaque.sculpt"),
    ("Text & art", "coaster", "SVG coaster", "assets/brand/renders/coaster.sculpt"),
    ("Text & art", "sign", "Two-line door sign", PG + "sign.sculpt"),
    ("Text & art", "relief", "Picture relief (PNG)", PG + "relief.sculpt"),
    ("Text & art", "mandala", "SVG mandala inlay", PG + "mandala.sculpt"),
    ("Shapes & mechanical", "gears", "Spur gears", PG + "gears.sculpt"),
    ("Shapes & mechanical", "bolt", "Bolt & nut", PG + "bolt.sculpt"),
    ("Shapes & mechanical", "knob", "Knurled knob", PG + "knob.sculpt"),
    ("Shapes & mechanical", "vase", "Spline vase", PG + "vase.sculpt"),
    ("Shapes & mechanical", "repair", "Repair a broken STL", PG + "repair.sculpt"),
    ("Language features", "batteries", "Sizes + assert: battery holder", PG + "batteries.sculpt"),
    ("Language features", "twistcup", "def + loft: twisted cup", PG + "twistcup.sculpt"),
    ("Language features", "bracket", "lay_flat(): shelf bracket", PG + "bracket.sculpt"),
    # the best of the gallery (examples/gallery, gallery.html): id = gallery id, so gallery.html links #ex=<id>
    ("Gallery picks", "spice-rack", "Spice rack (45° hollow steps)", GAL + "kitchen/spice-rack.sculpt"),
    ("Gallery picks", "egg-holder", "Egg holder", GAL + "kitchen/egg-holder.sculpt"),
    ("Gallery picks", "fidget-spinner", "Fidget spinner (608 bearing)", GAL + "toys/fidget-spinner.sculpt"),
    ("Gallery picks", "dice-tower", "Dice tower", GAL + "toys/dice-tower.sculpt"),
    ("Gallery picks", "watch", "Wristwatch (materials)", GAL + "product/watch.sculpt"),
    ("Gallery picks", "desk-lamp", "Desk lamp (glowing bulb)", GAL + "product/desk-lamp.sculpt"),
    ("Gallery picks", "spiral-staircase", "Spiral staircase (inst)", GAL + "architecture/spiral-staircase.sculpt"),
    ("Gallery picks", "trefoil-knot", "Trefoil knot (sweep)", GAL + "art/trefoil-knot.sculpt"),
    ("Gallery picks", "cottage", "Low-poly cottage", GAL + "game-assets/cottage.sculpt"),
]
# Files the examples read, attached in the playground under these names (only to a script that
# names them). Binary files travel as data: URLs in the page's JSON.
EXAMPLE_ASSETS = {
    "logo.svg": "bench/maker_assets/logo.svg",
    "mandala.svg": PG + "mandala.svg",
    "flower.png": PG + "flower.png",
    "broken.stl": "bench/maker_assets/broken.stl",
}


def esc(s: str) -> str:
    return html.escape(str(s), quote=True)


def warn(msg: str) -> None:
    print(f"WARN: {msg}", file=sys.stderr)


# ============================================================================== highlighting
# Same token classes as the README banner and the playground editor (static/highlight.js).
PIPE_RE = re.compile(
    r"(?P<com>#.*$)|(?P<str>\"(?:[^\"\\]|\\.)*\"?|'(?:[^'\\]|\\.)*'?)|(?P<num>\b\d+(?:\.\d+)?(?:e[-+]?\d+)?\b)"
    r"|(?P<fn>[A-Za-z_]\w*)(?=\s*\()|(?P<word>[A-Za-z_]\w*)|(?P<op>\||=(?!=))|(?P<p>[(),\[\]:])")
PIPE_KW = {"if", "else", "for", "in", "and", "or", "not", "def", "return", "true", "false", "True", "False", "assert"}


def hl_pipe_line(line: str) -> str:
    out, last = [], 0
    for m in PIPE_RE.finditer(line):
        out.append(esc(line[last:m.start()]))
        k = m.lastgroup
        if k == "word":
            k = "kw" if m.group() in PIPE_KW else "name"
        out.append(f'<span class="t-{k}">{esc(m.group())}</span>')
        last = m.end()
    out.append(esc(line[last:]))
    return "".join(out)


SH_RE = re.compile(r"(?P<com>(?:^|(?<=\s))#.*$)|(?P<str>\"(?:[^\"\\]|\\.)*\"|'[^']*')|(?P<flag>(?<![\w/])--?[A-Za-z][\w-]*)"
                   r"|(?P<op>\||&&|\\$)")


def hl_shell_line(line: str) -> str:
    m0 = re.match(r"^(\s*)(\$ )?([A-Za-z_./][\w./+-]*)", line)
    out, last = [], 0
    if m0 and not line.lstrip().startswith("#"):
        if m0.group(2):
            out.append(esc(m0.group(1)) + '<span class="t-pr">$</span> ')
        else:
            out.append(esc(m0.group(1)))
        out.append(f'<span class="t-fn">{esc(m0.group(3))}</span>')
        last = m0.end()
    for m in SH_RE.finditer(line, last):
        out.append(esc(line[last:m.start()]))
        out.append(f'<span class="t-{m.lastgroup}">{esc(m.group())}</span>')
        last = m.end()
    out.append(esc(line[last:]))
    return "".join(out)


def hl_output_line(line: str) -> str:
    m = re.match(r"^(OK|ERR|FAIL|WARN|NOTE|PRINT)\b(.*)$", line)
    if m:
        cls = {"OK": "ok", "ERR": "err", "FAIL": "err", "WARN": "warn", "NOTE": "warn", "PRINT": "fn"}[m.group(1)]
        rest = esc(m.group(2))
        rest = re.sub(r": ok$", ': <span class="t-ok">ok</span>', rest)
        return f'<span class="t-{cls}">{m.group(1)}</span>{rest}'
    m = re.match(r"^- (\S+) (ok|FAIL|NO)\b(.*)$", line)
    if m:
        st = "ok" if m.group(2) == "ok" else "err"
        return f'- <span class="t-name">{esc(m.group(1))}</span> <span class="t-{st}">{m.group(2)}</span>{esc(m.group(3))}'
    return esc(line)


JSON_RE = re.compile(r"(?P<key>\"(?:[^\"\\]|\\.)*\"(?=\s*:))|(?P<str>\"(?:[^\"\\]|\\.)*\")|(?P<num>-?\b\d+(?:\.\d+)?\b)"
                     r"|(?P<kw>\b(?:true|false|null)\b)|(?P<com>(?:^|(?<=\s))(?://|#).*$)")
JS_RE = re.compile(r"(?P<com>//.*$)|(?P<str>\"(?:[^\"\\]|\\.)*\"|'(?:[^'\\]|\\.)*'|`[^`]*`)|(?P<num>\b\d+(?:\.\d+)?\b)"
                   r"|(?P<kw>\b(?:import|from|export|default|const|let|var|await|async|function|return|new|if|else)\b)"
                   r"|(?P<fn>[A-Za-z_$][\w$]*)(?=\s*\()")


def hl_generic(line: str, rx: re.Pattern, rename: dict | None = None) -> str:
    out, last = [], 0
    for m in rx.finditer(line):
        out.append(esc(line[last:m.start()]))
        k = (rename or {}).get(m.lastgroup, m.lastgroup)
        out.append(f'<span class="t-{k}">{esc(m.group())}</span>')
        last = m.end()
    out.append(esc(line[last:]))
    return "".join(out)


def highlight(code: str, lang: str) -> str:
    lang = (lang or "").lower()
    if lang in ("python", "py", "sculpt", "pipe", "codesculpt"):
        f = hl_pipe_line
    elif lang in ("bash", "sh", "shell", "console", "zsh"):
        f = hl_shell_line
    elif lang in ("text", "txt", "output", ""):
        f = hl_output_line
    elif lang in ("json", "jsonc", "toml"):
        return "\n".join(hl_generic(l, JSON_RE, {"key": "name"}) for l in code.split("\n"))
    elif lang in ("js", "javascript", "mjs", "ts", "typescript"):
        return "\n".join(hl_generic(l, JS_RE) for l in code.split("\n"))
    else:
        return esc(code)
    return "\n".join(f(l) for l in code.split("\n"))


# ============================================================================== markdown
FENCE = re.compile(r"^( {0,3})(`{3,}|~{3,})[ \t]*([^`\s]*)[^`]*$")
HEADING = re.compile(r"^ {0,3}(#{1,6})(?:[ \t]+(.*?))?(?:[ \t]+#+)?[ \t]*$")
HR = re.compile(r"^ {0,3}([-*_])(?:[ \t]*\1){2,}[ \t]*$")
BULLET = re.compile(r"^( {0,3})([-*+])([ \t]+|$)(.*)$")
ORDERED = re.compile(r"^( {0,3})(\d{1,9})([.)])([ \t]+|$)(.*)$")
QUOTE = re.compile(r"^ {0,3}> ?(.*)$")
TABLE_SEP = re.compile(r"^ {0,3}\|?[ \t]*:?-+:?[ \t]*(\|[ \t]*:?-+:?[ \t]*)*\|?[ \t]*$")


def gh_slug(text: str) -> str:
    """GitHub's heading anchor: lower case, drop punctuation, spaces to hyphens."""
    s = text.strip().lower()
    s = re.sub(r"[^\w\- ]", "", s)
    return s.replace(" ", "-")


def strip_tags(h: str) -> str:
    return html.unescape(re.sub(r"<[^>]+>", "", h))


class Markdown:
    """A small CommonMark subset: what the CodeSculpt docs use (headings, paragraphs, nested lists
    with code blocks inside, fenced code with a language, GFM tables, block quotes, rules, inline
    code, links, images, bold and italic). Raw HTML is escaped, never passed through."""

    def __init__(self, link_fn):
        self.link_fn = link_fn
        self.headings: list[tuple[int, str, str]] = []  # (level, id, html)
        self.ids: dict[str, int] = {}
        self.title = ""

    # ---------------------------------------------------------------- blocks
    def render(self, text: str) -> str:
        lines = [l.expandtabs(4).rstrip("\n") for l in text.replace("\r\n", "\n").split("\n")]
        return "\n".join(self.blocks(lines))

    def starts_block(self, line: str) -> bool:
        if FENCE.match(line) or HEADING.match(line) or HR.match(line) or QUOTE.match(line):
            return True
        mb = BULLET.match(line)
        if mb and mb.group(4).strip():
            return True
        mo = ORDERED.match(line)
        return bool(mo and mo.group(2) == "1" and mo.group(5).strip())

    def blocks(self, lines: list[str], tight: bool = False) -> list[str]:
        out: list[str] = []
        i, n = 0, len(lines)
        while i < n:
            line = lines[i]
            if not line.strip():
                i += 1
                continue
            m = FENCE.match(line)
            if m:
                indent, fence, lang = len(m.group(1)), m.group(2), m.group(3)
                close = re.compile(r"^ {0,3}" + re.escape(fence[0]) + "{" + str(len(fence)) + r",}[ \t]*$")
                body = []
                i += 1
                while i < n and not close.match(lines[i]):
                    l = lines[i]
                    k = 0
                    while k < indent and k < len(l) and l[k] == " ":
                        k += 1
                    body.append(l[k:])
                    i += 1
                i += 1
                out.append(self.code_block("\n".join(body), lang))
                continue
            m = HEADING.match(line)
            if m:
                out.append(self.heading(len(m.group(1)), m.group(2) or ""))
                i += 1
                continue
            if HR.match(line):
                out.append("<hr>")
                i += 1
                continue
            if QUOTE.match(line):
                q = []
                while i < n and lines[i].strip():
                    mq = QUOTE.match(lines[i])
                    q.append(mq.group(1) if mq else lines[i])
                    i += 1
                out.append("<blockquote>" + "\n".join(self.blocks(q)) + "</blockquote>")
                continue
            if "|" in line and i + 1 < n and TABLE_SEP.match(lines[i + 1]) and "-" in lines[i + 1]:
                i = self.table(lines, i, out)
                continue
            if (BULLET.match(line) and not HR.match(line)) or ORDERED.match(line):
                i = self.list_block(lines, i, out)
                continue
            para = [line]
            i += 1
            while i < n and lines[i].strip() and not self.starts_block(lines[i]):
                para.append(lines[i])
                i += 1
            body = self.inline_lines(para)
            out.append(body if tight else f"<p>{body}</p>")
        return out

    def marker(self, line: str):
        mb = BULLET.match(line)
        if mb and not HR.match(line):
            sp = len(mb.group(3))
            co = len(mb.group(1)) + 1 + (sp if 1 <= sp <= 4 else 1)
            return ("ul", mb.group(2), co, mb.group(4), None)
        mo = ORDERED.match(line)
        if mo:
            sp = len(mo.group(4))
            co = len(mo.group(1)) + len(mo.group(2)) + 1 + (sp if 1 <= sp <= 4 else 1)
            return ("ol", mo.group(3), co, mo.group(5), int(mo.group(2)))
        return None

    def list_block(self, lines: list[str], i: int, out: list[str]) -> int:
        n = len(lines)
        kind, ch, _, _, start = self.marker(lines[i])
        items: list[list[str]] = []
        loose = False
        while i < n:
            mk = self.marker(lines[i])
            if not mk or mk[0] != kind or mk[1] != ch:
                break
            _, _, co, content, _ = mk
            item = [content]
            i += 1
            while i < n:
                l = lines[i]
                if not l.strip():
                    item.append("")
                    i += 1
                    continue
                lead = len(l) - len(l.lstrip(" "))
                if lead >= co:
                    item.append(l[co:])
                    i += 1
                    continue
                if item[-1] == "" or self.starts_block(l) or self.marker(l):
                    break
                item.append(l.strip())  # lazy paragraph continuation
                i += 1
            trailing = 0
            while item and item[-1] == "":
                item.pop()
                trailing += 1
            if trailing and i < n and self.marker(lines[i]) and self.marker(lines[i])[:2] == (kind, ch):
                loose = True
            in_fence = False
            for k, l in enumerate(item):
                if FENCE.match(l):
                    in_fence = not in_fence
                elif not l.strip() and not in_fence and k + 1 < len(item):
                    loose = True
            items.append(item)
            if trailing and not (i < n and self.marker(lines[i])):
                break
        lis = []
        for item in items:
            inner = "\n".join(self.blocks(item, tight=not loose))
            lis.append(f"<li>{inner}</li>")
        attr = f' start="{start}"' if kind == "ol" and start not in (None, 1) else ""
        out.append(f"<{kind}{attr}>\n" + "\n".join(lis) + f"\n</{kind}>")
        return i

    @staticmethod
    def split_row(line: str) -> list[str]:
        s = line.strip()
        if s.startswith("|"):
            s = s[1:]
        if s.endswith("|") and not s.endswith("\\|"):
            s = s[:-1]
        return [c.strip().replace("\\|", "|") for c in re.split(r"(?<!\\)\|", s)]

    def table(self, lines: list[str], i: int, out: list[str]) -> int:
        head = self.split_row(lines[i])
        aligns = []
        for c in self.split_row(lines[i + 1]):
            left, right = c.startswith(":"), c.endswith(":")
            aligns.append("center" if left and right else "right" if right else "left" if left else "")
        i += 2
        rows = []
        while i < len(lines) and lines[i].strip() and "|" in lines[i]:
            rows.append(self.split_row(lines[i]))
            i += 1

        def cell(tag, txt, k):
            al = aligns[k] if k < len(aligns) and aligns[k] else ""
            st = f' style="text-align:{al}"' if al else ""
            return f"<{tag}{st}>{self.inline(txt)}</{tag}>"

        th = "".join(cell("th", c, k) for k, c in enumerate(head))
        body = "".join("<tr>" + "".join(cell("td", r[k] if k < len(r) else "", k) for k in range(len(head))) + "</tr>"
                       for r in rows)
        out.append(f'<div class="table-wrap"><table><thead><tr>{th}</tr></thead><tbody>{body}</tbody></table></div>')
        return i

    def code_block(self, code: str, lang: str) -> str:
        label = esc(lang) if lang else ""
        cls = f' class="lang-{esc(lang)}"' if lang else ""
        return (f'<div class="code" data-lang="{label}"><pre><code{cls}>{highlight(code, lang)}</code></pre></div>')

    def heading(self, level: int, text: str) -> str:
        inner = self.inline(text)
        if level == 1 and not self.title:
            self.title = strip_tags(inner)
            return f"<h1>{inner}</h1>"
        base = gh_slug(strip_tags(inner)) or "section"
        hid = base
        if base in self.ids:
            self.ids[base] += 1
            hid = f"{base}-{self.ids[base]}"
        else:
            self.ids[base] = 0
        self.headings.append((level, hid, inner))
        return (f'<h{level} id="{hid}">{inner}<a class="hd-anchor" href="#{hid}" aria-label="Link to this section">#</a></h{level}>')

    # ---------------------------------------------------------------- inline
    def inline_lines(self, lines: list[str]) -> str:
        parts = []
        for k, l in enumerate(lines):
            brk = k < len(lines) - 1 and (l.endswith("  ") or l.endswith("\\"))
            l = l.strip()
            if brk and l.endswith("\\"):
                l = l[:-1]
            parts.append(self.inline(l) + ("<br>" if brk else ""))
        return "\n".join(parts)

    def inline(self, text: str) -> str:
        stash: list[str] = []

        def keep(h: str) -> str:
            stash.append(h)
            return f"\x00{len(stash) - 1}\x00"

        def code_repl(m):
            body = m.group(2)
            if len(body) >= 2 and body[0] == " " and body[-1] == " " and body.strip():
                body = body[1:-1]
            return keep(f"<code>{esc(body)}</code>")

        text = re.sub(r"(?<!`)(`+)(?!`)(.+?)(?<!`)\1(?!`)", code_repl, text)
        text = re.sub(r"\\([\\`*_{}\[\]()#+\-.!|<>~\"'])", lambda m: keep(esc(m.group(1))), text)
        text = re.sub(r"<(https?://[^>\s]+)>", lambda m: keep(self.anchor(m.group(1), esc(m.group(1)))), text)

        def img_repl(m):
            alt, src = m.group(1), m.group(2)
            href, _ = self.link_fn(src, image=True)
            return keep(f'<img src="{esc(href)}" alt="{esc(alt)}" loading="lazy">')

        text = re.sub(r"!\[([^\]]*)\]\(([^)\s]+)(?:\s+\"[^\"]*\")?\)", img_repl, text)

        def link_repl(m):
            label, href, title = m.group(1), m.group(2).strip("<>"), m.group(3)
            return keep(self.anchor(href, self.finish(label), title))

        text = re.sub(r"\[((?:[^\[\]]|\[[^\[\]]*\])*)\]\(\s*(<[^>]*>|[^)\s]+)(?:\s+\"([^\"]*)\")?\s*\)", link_repl, text)
        text = self.finish(text)
        while "\x00" in text:
            text = re.sub(r"\x00(\d+)\x00", lambda m: stash[int(m.group(1))], text)
        return text

    @staticmethod
    def finish(t: str) -> str:
        t = esc(t)
        t = re.sub(r"\*\*(?=\S)(.+?)(?<=\S)\*\*", r"<strong>\1</strong>", t)
        t = re.sub(r"(?<![\w_])__(?=\S)(.+?)(?<=\S)__(?![\w_])", r"<strong>\1</strong>", t)
        t = re.sub(r"(?<![*\w])\*(?=[^\s*])(.+?)(?<=[^\s*])\*(?![*\w])", r"<em>\1</em>", t)
        t = re.sub(r"(?<![\w_])_(?=[^\s_])(.+?)(?<=[^\s_])_(?![\w_])", r"<em>\1</em>", t)
        return t

    def anchor(self, href: str, label_html: str, title: str | None = None) -> str:
        url, external = self.link_fn(href)
        t = f' title="{esc(title)}"' if title else ""
        ext = ' rel="noopener"' if external else ""
        return f'<a href="{esc(url)}"{t}{ext}>{label_html}</a>'


# ============================================================================== docs
class DocLinks:
    """Rewrite links in a doc: other rendered docs become their .html page, other repository
    files their GitHub page; internal anchors are recorded for the link check."""

    def __init__(self):
        self.internal: list[tuple[str, str, str]] = []  # (from slug, to slug, anchor)

    def for_doc(self, src: str, slug: str):
        def fn(href: str, image: bool = False):
            if re.match(r"^[a-zA-Z][a-zA-Z0-9+.-]*:", href) or href.startswith("//"):
                return href, True
            if href.startswith("#"):
                self.internal.append((slug, slug, href[1:]))
                return href, False
            path, _, frag = href.partition("#")
            target = posixpath.normpath(posixpath.join(posixpath.dirname(src), path)) if path else src
            if target in DOC_BY_SRC:
                to = DOC_BY_SRC[target][1]
                if frag:
                    self.internal.append((slug, to, frag))
                return f"{to}.html" + (f"#{frag}" if frag else ""), False
            p = ROOT / target
            if not p.exists():
                warn(f"{src}: link to missing file {href}")
            if image:
                return f"https://raw.githubusercontent.com/AmChuri/codesculpt/main/{target}", True
            kind = "tree" if p.is_dir() else "blob"
            return f"{GH}/{kind}/main/{target}" + (f"#{frag}" if frag else ""), True
        return fn


def first_paragraph(md: str) -> str:
    for block in re.split(r"\n\s*\n", md):
        b = block.strip()
        if b and not b.startswith(("#", "```", "|", "-", ">", "<")):
            t = re.sub(r"\[([^\]]+)\]\([^)]+\)", r"\1", " ".join(b.split()))
            t = t.replace("`", "").replace("**", "")
            return t if len(t) < 200 else t[:197].rsplit(" ", 1)[0] + "…"
    return ""


def render_docs():
    links = DocLinks()
    pages = []
    for src, slug, group, short in DOCS:
        text = (ROOT / src).read_text(encoding="utf-8")
        md = Markdown(links.for_doc(src, slug))
        body = md.render(text)
        desc = first_paragraph(text) or ("What changed in each release, including the changes merged from upstream Sculta."
                                         if slug == "changelog" else short)
        pages.append({"src": src, "slug": slug, "group": group, "short": short, "title": md.title or short,
                      "desc": desc, "body": body, "headings": md.headings})
    ids = {p["slug"]: {h[1] for h in p["headings"]} for p in pages}
    broken = [(f, t, a) for f, t, a in links.internal if a not in ids.get(t, set())]
    for f, t, a in broken:
        warn(f"docs/{f}.html: link to {t}.html#{a}: no such heading")
    return pages, broken


def search_index(pages) -> list[dict]:
    """One entry per h2/h3 section: page, heading, anchor and its plain text."""
    out = []
    for p in pages:
        chunks = re.split(r'(?=<h[23] id=")', p["body"])
        for ch in chunks:
            m = re.match(r'<h([23]) id="([^"]+)">(.*?)<a class="hd-anchor"', ch, re.S)
            text = re.sub(r"\s+", " ", strip_tags(re.sub(r"<h[1-6][^>]*>.*?</h[1-6]>", " ", ch, flags=re.S))).strip()
            if m:
                out.append({"p": p["slug"], "t": p["short"], "h": strip_tags(m.group(3)).strip(), "a": m.group(2), "x": text})
            elif text:
                out.append({"p": p["slug"], "t": p["short"], "h": p["title"], "a": "", "x": text})
    return out


# ============================================================================== shared page parts
def svg_inline(path: Path, cls: str) -> str:
    s = path.read_text(encoding="utf-8").strip()
    # the logo paths carry 14-digit coordinates: two decimals are plenty at any size it is shown
    s = re.sub(r"\d+\.\d{3,}", lambda m: (f"{float(m.group()):.2f}").rstrip("0").rstrip("."), s)
    s = re.sub(r'\s(width|height)="[^"]*"', "", s, count=2)
    s = s.replace("<svg ", f'<svg class="{cls}" aria-hidden="true" focusable="false" ', 1).replace(' role="img" aria-label="CodeSculpt"', "")
    s = s.replace('id="csg"', f'id="csg-{cls}"').replace("url(#csg)", f"url(#csg-{cls})")
    return s


def wordmark(cls: str) -> str:
    # the dark and light wordmarks differ only in the letter colour: use the text colour instead
    s = svg_inline(ROOT / "assets/brand/logo/wordmark-dark.svg", cls)
    return s.replace('fill="#F5EFE6"', 'fill="currentColor"')


ICONS = {
    "github": '<svg viewBox="0 0 16 16" aria-hidden="true"><path fill="currentColor" d="M8 0C3.58 0 0 3.58 0 8c0 3.54 2.29 6.53 5.47 7.59.4.07.55-.17.55-.38 0-.19-.01-.82-.01-1.49-2.01.37-2.53-.49-2.69-.94-.09-.23-.48-.94-.82-1.13-.28-.15-.68-.52-.01-.53.63-.01 1.08.58 1.23.82.72 1.21 1.87.87 2.33.66.07-.52.28-.87.51-1.07-1.78-.2-3.64-.89-3.64-3.95 0-.87.31-1.59.82-2.15-.08-.2-.36-1.02.08-2.12 0 0 .67-.21 2.2.82.64-.18 1.32-.27 2-.27.68 0 1.36.09 2 .27 1.53-1.04 2.2-.82 2.2-.82.44 1.1.16 1.92.08 2.12.51.56.82 1.27.82 2.15 0 3.07-1.87 3.75-3.65 3.95.29.25.54.73.54 1.48 0 1.07-.01 1.93-.01 2.2 0 .21.15.46.55.38A8.013 8.013 0 0016 8c0-4.42-3.58-8-8-8z"/></svg>',
    "sun": '<svg class="i-sun" viewBox="0 0 24 24" aria-hidden="true"><circle cx="12" cy="12" r="4"/><path d="M12 2v2M12 20v2M4.9 4.9l1.4 1.4M17.7 17.7l1.4 1.4M2 12h2M20 12h2M4.9 19.1l1.4-1.4M17.7 6.3l1.4-1.4"/></svg>',
    "moon": '<svg class="i-moon" viewBox="0 0 24 24" aria-hidden="true"><path d="M20 14.5A8 8 0 0 1 9.5 4 8 8 0 1 0 20 14.5z"/></svg>',
}

THEME_BOOT = ('<script>(function(){var t=null;try{t=localStorage.getItem("cs-theme")}catch(e){}'
              'if(t!=="dark"&&t!=="light")t=matchMedia("(prefers-color-scheme: dark)").matches?"dark":"light";'
              'var d=document.documentElement;d.dataset.theme=t;d.classList.add("js")})()</script>')


def head(root: str, extra_css: str = "") -> str:
    css = f'<link rel="stylesheet" href="{root}static/{extra_css}">' if extra_css else ""
    return (f'{THEME_BOOT}\n<link rel="icon" href="{root}static/icon.svg" type="image/svg+xml">\n'
            f'<link rel="preload" href="{root}brand/fonts/inter-latin-400-normal.woff2" as="font" type="font/woff2" crossorigin>\n'
            f'<link rel="stylesheet" href="{root}brand/tokens.css">\n<link rel="stylesheet" href="{root}static/site.css">{css}\n'
            f'<meta name="theme-color" content="#0E0F12" media="(prefers-color-scheme: dark)">\n'
            f'<meta name="theme-color" content="#F6F1E7" media="(prefers-color-scheme: light)">\n'
            f'<script src="{root}static/theme.js" defer></script>')


def social(title: str, desc: str, path: str) -> str:
    return (f'<meta name="description" content="{esc(desc)}">\n'
            f'<meta property="og:type" content="website">\n<meta property="og:title" content="{esc(title)}">\n'
            f'<meta property="og:description" content="{esc(desc)}">\n<meta property="og:url" content="{SITE_URL}{path}">\n'
            f'<meta property="og:image" content="{SITE_URL}static/social-card.png">\n'
            f'<meta name="twitter:card" content="summary_large_image">\n<meta name="twitter:title" content="{esc(title)}">\n'
            f'<meta name="twitter:description" content="{esc(desc)}">\n<link rel="canonical" href="{SITE_URL}{path}">')


def header(root: str, current: str) -> str:
    def nav(href, label, key, cls=""):
        cur = ' aria-current="page"' if key == current else ""
        c = f' class="{cls}"' if cls else ""
        return f'<a href="{href}"{cur}{c}>{label}</a>'
    return (
        '<a class="skip" href="#main">Skip to content</a>\n'
        '<header class="top"><div class="wrap">'
        f'<a class="brandlink" href="{root}index.html" aria-label="CodeSculpt home">{wordmark("wm")}'
        f'{svg_inline(ROOT / "assets/brand/logo/mark.svg", "mk")}</a>'
        '<nav class="nav" aria-label="Main">'
        + nav(f"{root}gallery.html", "Gallery", "gallery")
        + nav(f"{root}playground.html", "Playground", "playground")
        + nav(f"{root}compare.html", "Compare", "compare")
        + nav(f"{root}docs/index.html", "Docs", "docs")
        + nav(f"{root}index.html#install", "Install", "install", "hide-sm")
        + f'<a class="iconlink" href="{GH}" aria-label="CodeSculpt on GitHub" rel="noopener">{ICONS["github"]}</a>'
        + f'<button class="iconbtn theme-toggle" type="button" data-theme-toggle aria-label="Switch light or dark theme" title="Switch light / dark">{ICONS["moon"]}{ICONS["sun"]}</button>'
        '</nav></div></header>')


def footer(root: str, version: str) -> str:
    return f"""<footer class="foot"><div class="wrap">
<div class="cols">
  <div><a class="brandlink" href="{root}index.html" aria-label="CodeSculpt home">{wordmark("wm-foot")}</a>
    <p>Code-first 3D modelling for LLM agents and makers: model, view, render and print. Version {esc(version)}.</p>
    <p>No cookies, no analytics, no third-party requests. The playground runs in your browser.</p></div>
  <div><h2>Use it</h2><ul>
    <li><a href="{root}gallery.html">Gallery</a></li>
    <li><a href="{root}playground.html">Playground</a></li>
    <li><a href="{root}compare.html">Compare</a></li>
    <li><a href="{root}index.html#install">Install</a></li>
    <li><a href="{root}docs/maker-quickstart.html">Maker quickstart</a></li>
    <li><a href="{root}docs/agent-setup.html">Agent setup</a></li></ul></div>
  <div><h2>Reference</h2><ul>
    <li><a href="{root}docs/maker.html">Maker toolkit</a></li>
    <li><a href="{root}docs/cli.html">CLI</a></li>
    <li><a href="{root}docs/language-and-formats.html">Language and formats</a></li>
    <li><a href="{root}docs/changelog.html">Changelog</a></li></ul></div>
  <div><h2>Project</h2><ul>
    <li><a href="{GH}" rel="noopener">GitHub</a></li>
    <li><a href="https://www.npmjs.com/package/codesculpt" rel="noopener">npm</a></li>
    <li><a href="{GH}/releases" rel="noopener">Releases</a></li>
    <li><a href="{GH}/issues" rel="noopener">Issues</a></li></ul></div>
</div>
<p class="legal">CodeSculpt is free software under the <a href="{GH}/blob/main/LICENSE" rel="noopener">GNU GPL v3.0 or later</a>.
It is a fork of <a href="https://github.com/wrong-nebula/sculta" rel="noopener">Sculta</a> by wrong-nebula (same licence), which built the
manifold kernel and the pipe language; see <a href="{GH}/blob/main/NOTICE.md" rel="noopener">NOTICE.md</a>.
The built-in <code>text3d</code> font is Nunito Bold (<a href="{GH}/blob/main/crates/codesculpt-core/fonts/OFL.txt" rel="noopener">SIL Open Font License 1.1</a>);
this site uses Space Grotesk, Inter and JetBrains Mono (<a href="{root}brand/fonts/OFL.txt">SIL Open Font License 1.1</a>).</p>
</div></footer>"""


# ============================================================================== landing data
def banner_data() -> dict:
    js = (ROOT / "assets/brand/banner.data.js").read_text(encoding="utf-8")
    m = re.search(r"window\.BANNER\s*=\s*(\{.*\})\s*;\s*$", js, re.S)
    if not m:
        sys.exit("assets/brand/banner.data.js: cannot find window.BANNER = {...};")
    return json.loads(m.group(1))


def bench_host(data: dict) -> str:
    src = data["stats"]["sources"]["three_way"]
    p = ROOT / src.replace(".md", ".json")
    try:
        doc = json.loads(p.read_text())
        host = doc["host"]
    except (OSError, KeyError, ValueError):
        return ""
    name = "an Apple-silicon Mac" if host.startswith("Darwin") and "arm64" in host else host
    power = doc.get("power")  # e.g. "battery, Low Power Mode": it slows every arm alike
    return f"{name} ({power.replace('battery', 'on battery')})" if power and power != "AC power" else name


def canonical_caption(st: dict, blob: str) -> str:
    """One sentence on the canonical 12-task run (bench/canonical_three_way.py), if banner.data has it."""
    can, src = st.get("canonical"), st.get("sources", {}).get("canonical")
    if not can or not src:
        return ""
    a = can["arms"]
    return (f'Canonical upstream tasks: CodeSculpt {a["codesculpt"]["passed"]}/{a["codesculpt"]["tasks"]}, '
            f'Sculta {a["sculta"]["passed"]}/{a["sculta"]["tasks"]}, Blender {a["blender"]["passed"]}/{a["blender"]["tasks"]} '
            f'verified against the reference meshes, median {a["codesculpt"]["median_ms"]:.0f} ms vs {a["blender"]["median_ms"]:,.0f} ms '
            f'(<a href="{blob}bench/canonical_three_way.py" rel="noopener">bench/canonical_three_way.py</a>, '
            f'<a href="{blob}{esc(src)}" rel="noopener">results</a>). ')


def ratio(r: float) -> str:
    """14.2 -> 14×, 101.7 -> 100×, 208 -> 200×: the rounded factor the story quotes."""
    return f"{r:.0f}×" if r < 20 else f"{round(r, -1) if r < 150 else round(r, -2):.0f}×"


def story_parts(st: dict) -> dict:
    """The headline against Blender, from the same benchmark numbers as the tiles."""
    cs, bl = st["arms"]["codesculpt"], st["arms"]["blender"]
    return {"story_tokens": ratio(bl["tokens"] / cs["tokens"]), "story_speed": ratio(bl["task_ms"] / cs["task_ms"]),
            "story_size": ratio(bl["install_mb"] / cs["install_mb"]), "story_mb": f'{cs["install_mb"]:.1f} MB',
            "story_blender_mb": f'{bl["install_mb"]:.0f} MB', "story_blender_version": bl["version"].split()[1]}


def landing_parts(data: dict, version: str) -> dict:
    st = data["stats"]
    blob = f"{GH}/blob/main/"
    tiles = []
    for t in st["tiles"]:
        tiles.append(
            f'<a class="tile c-{esc(t["color"])}" href="{blob}{esc(t["src"])}" rel="noopener">'
            f'<span class="v">{esc(t["value"])}</span><span class="l">{esc(t["label"])}</span>'
            f'<span class="s">{esc(t["sub"])}</span><span class="src-link">source <span class="fn">{esc(Path(t["src"]).name)}</span> ↗</span></a>')
    arms = st["arms"]
    tk, ns = st["nametag_tokens"], data["nametag_scripts"]
    rows = [("CodeSculpt", tk["codesculpt"], f'{ns["codesculpt"]["lines"]} lines', "orange"),
            (f'Sculta {arms["sculta"]["version"].split()[1]}', tk["sculta"], f'{ns["sculta"]["lines"]} lines', "teal"),
            (f'Blender {arms["blender"]["version"].split()[1]} bpy', tk["blender"],
             f'{ns["blender"]["task_lines"]} lines + {ns["blender"]["helper_lines"]}-line helper module', "magenta")]
    mx = max(r[1] for r in rows)
    approx = st.get("approx", "≈" if "estimate" in st.get("token_method", "estimate") else "")
    bars = "".join(
        f'<div class="bar c-{c}"><span class="who">{esc(w)}<small>{esc(note)}</small></span>'
        f'<span class="track"><span class="fill" style="width:{100 * n / mx:.1f}%"></span></span>'
        f'<span class="num">{approx}{n:,}</span></div>' for w, n, note, c in rows)
    host = bench_host(data)
    cs = arms["codesculpt"]
    caption = (f'Measured {esc(st["date"])} with {esc(cs["version"])}' + (f" on {esc(host)}" if host else "") + ". "
               f'Maker benchmark: {cs["tasks"]} print tasks with reference scripts, checked geometry and OrcaSlicer slicing'
               + (f', {cs["colour_ok"]}/{cs["colour_tasks"]} multi-colour <code>.bambu.3mf</code> projects with every part on its own filament slot'
                  if cs.get("colour_tasks") else "")
               + f' (<a href="{blob}bench/three_way.py" rel="noopener">bench/three_way.py</a>, '
               f'<a href="{blob}{esc(st["sources"]["three_way"])}" rel="noopener">results</a>). '
               + ('Tokens are a bytes/4 estimate' if approx else 'Tokens are exact o200k_base counts (tiktoken)')
               + f'; each bpy script carries a {ns["blender"]["helper_lines"]}-line helper module. '
               + canonical_caption(st, blob)
               + f'Booleans: a 100-hole plate against Sculta {esc(arms["sculta"]["version"].split()[1])} '
               f'(<a href="{blob}bench/csg_bench.py" rel="noopener">bench/csg_bench.py</a>, '
               f'<a href="{blob}{esc(st["sources"]["csg"])}" rel="noopener">results</a>).')

    cards = []
    for c in data["cards"]:
        badges = "".join(f'<span class="badge {esc(b["kind"])}">{esc(b["text"])}</span>' for b in c["badges"])
        if c.get("filaments"):
            n = c["filaments"]
            badges += f'<span class="badge">{n} filament{"s" if n > 1 else ""}</span>'
        sl = (f'<span class="slice" title="OrcaSlicer, Bambu Lab A1, 0.20 mm, PLA">{esc(c["slice"])}</span>'
              if c.get("slice") else "")
        cid = esc(c["id"])
        cards.append(
            f'<article class="panel card"><div class="ph">'
            f'<img data-light="static/renders/{cid}-light.webp" data-dark="static/renders/{cid}-dark.webp" '
            f'width="720" height="480" alt="{esc(c["label"])}, rendered by codesculpt" loading="lazy" decoding="async">'
            f'<noscript><img src="static/renders/{cid}-light.webp" width="720" height="480" alt="{esc(c["label"])}"></noscript>'
            f'<code>{esc(c["what"])}</code></div>'
            f'<div class="info"><div class="t"><h3>{esc(c["label"])}</h3>{sl}</div><div class="badges">{badges}</div>'
            f'<div class="links"><a href="playground.html#ex={cid}">Open in playground</a>'
            f'<a href="{blob}{esc(c["script"])}" rel="noopener">Script ↗</a></div></div></article>')

    lines = data["script"]["lines"]
    src = "".join(f'<span class="ln">{hl_pipe_line(l) or " "}</span>' for l in lines)
    cmd = data["run"]["cmd"]
    cut = cmd.find(" --out")
    term = [f'<span class="t-pr">$</span> {esc(cmd[:cut])} \\' if cut > 0 else f'<span class="t-pr">$</span> {esc(cmd)}']
    if cut > 0:
        term.append("    " + esc(cmd[cut + 1:]))
    term += [hl_output_line(l) for l in data["run"]["out"]]
    hero_code = (
        f'<div class="tabbar"><span class="lights"><i></i><i></i><i></i></span><span class="file">{esc(data["script"]["name"])}</span>'
        f'<span class="meta">{len(lines)} lines · {"" if data["script"].get("tokens_exact") else "≈"}{data["script"]["tokens"]} tokens</span></div>'
        f'<pre class="src"><code>{src}</code></pre><pre class="term">{chr(10).join(term)}</pre>')
    return {
        "stat_tiles": "\n".join(tiles), "token_bars": bars, "stats_caption": caption, "cards": "\n".join(cards),
        "hero_code": hero_code, "checks_link": f"{blob}assets/brand/renders/checks.json",
        "bench_date": esc(st["date"]), "wordmark_big": wordmark("wm-hero"), **story_parts(st),
    }


def examples_json() -> str:
    assets = {}
    for name, path in EXAMPLE_ASSETS.items():
        raw = (ROOT / path).read_bytes()
        if path.endswith(".svg"):
            assets[name] = raw.decode("utf-8")
        else:
            mime = {".png": "image/png", ".stl": "model/stl"}.get(Path(path).suffix, "application/octet-stream")
            assets[name] = f"data:{mime};base64,{base64.b64encode(raw).decode('ascii')}"
    ex, seen = [], set()
    for group, eid, label, path in EXAMPLES:
        if not re.fullmatch(r"[a-z0-9-]+", eid) or eid in seen:
            sys.exit(f"playground example id '{eid}' must be unique and use a-z, 0-9 and '-' (it is the #ex= link)")
        seen.add(eid)
        code = (ROOT / path).read_text(encoding="utf-8")
        code = code.replace("../../../bench/maker_assets/logo.svg", "logo.svg")
        used = [n for n in assets if n in code]
        ex.append({"id": eid, "group": group, "label": label, "file": f"{eid}.sculpt", "code": code, "assets": used})
    unused = [n for n in assets if not any(n in e["assets"] for e in ex)]
    if unused:
        sys.exit(f"playground example files that no example uses: {', '.join(unused)}")
    s = json.dumps({"examples": ex, "assets": assets}, ensure_ascii=False, separators=(",", ":"))
    return s.replace("</", "<\\/")


# ============================================================================== gallery
GALLERY_JSON = ROOT / GAL / "gallery.json"
KIND_LABEL = {"print": "3D printing", "model": "3D modelling"}
CALL_RE = re.compile(r"\b([a-z_][a-z0-9_]*)\s*\(")


def fmt_tris(n: int) -> str:
    return f"{n:,}" if n < 10000 else f"{n / 1000:.0f}k"


def fmt_size(size: list) -> str:
    return " × ".join(f"{v:.0f}" for v in size) + " mm"


def fmt_print_time(s: dict) -> str:
    t = s["time"]  # "1h33m" or "37m39s": the cards show hours and minutes only
    return re.sub(r"(\d+h\d+m)\d+s$", r"\1", t)


def gallery_parts(out: Path) -> dict:
    """The gallery page: cards rendered here (they work without JavaScript), plus the data the page script
    needs for filters, the detail panel and in-browser downloads. Renders are copied to static/gallery/."""
    doc = json.loads(GALLERY_JSON.read_text(encoding="utf-8"))
    cats = {c["id"]: c for c in doc["categories"]}
    picks = {eid for _g, eid, _l, path in EXAMPLES if path.startswith(GAL)}
    (out / "static/gallery").mkdir(parents=True, exist_ok=True)
    cards, data = [], []
    for m in doc["models"]:
        mid, kind, cat = m["id"], m["kind"], cats[m["category"]]
        for bg in ("light", "dark"):
            src = ROOT / m["renders"][bg]
            if not src.exists():
                sys.exit(f"gallery: missing render {m['renders'][bg]} (python3 site/make_gallery.py --only {mid})")
            shutil.copy2(src, out / "static/gallery" / src.name)
        light, dark = f"static/gallery/{mid}-light.webp", f"static/gallery/{mid}-dark.webp"
        code = (ROOT / m["script"]).read_text(encoding="utf-8")
        calls = sorted(set(CALL_RE.findall(code)) - {"units", "color", "mat", "move", "rot", "range", "cos", "sin"})
        if kind == "print":
            s = m["slice"]
            stats = (f'<span class="stat" title="OrcaSlicer, Bambu Lab A1, 0.20 mm, PLA">{esc(fmt_print_time(s))} · {s["grams"]:.0f} g</span>'
                     + ('<span class="badge ok">PRINT ok</span>' if m.get("print_ok") else '<span class="badge">PRINT note</span>'))
        else:
            n, k = m["parts"], m.get("instances", 0)
            objs = (f'{n} part{"s" if n != 1 else ""}' if n else "") + (" + " if n and k else "") + (f"{k} instances" if k else "")
            stats = (f'<span class="stat">{objs} · {fmt_tris(m["tris"])} tris</span>'
                     f'<span class="stat">{esc(fmt_size(m["size"]))}</span>')
        q = " ".join([m["title"], m["description"], cat["label"], KIND_LABEL[kind], kind, mid.replace("-", " ")] + calls).lower()
        cards.append(
            f'<a class="panel gl-card" href="#m={mid}" id="card-{mid}" data-id="{mid}" data-kind="{kind}" data-cat="{esc(cat["id"])}" data-q="{esc(q)}">'
            f'<div class="ph"><img data-light="{light}" data-dark="{dark}" width="800" height="600" '
            f'alt="{esc(m["title"])}, rendered by codesculpt" loading="lazy" decoding="async">'
            f'<noscript><img src="{light}" width="800" height="600" alt="{esc(m["title"])}"></noscript>'
            f'<span class="kind {kind}">{"3D print" if kind == "print" else "3D model"}</span>'
            f'<span class="lines">{m["lines"]} lines</span></div>'
            f'<div class="info"><h3>{esc(m["title"])}</h3><p class="desc">{esc(m["description"])}</p>'
            f'<div class="meta">{stats}</div></div></a>')
        d = {k: m[k] for k in ("id", "title", "kind", "description", "script", "lines", "parts", "tris", "size", "volume")}
        d.update(cat=cat["id"], catLabel=cat["label"], code=code, light=light, dark=dark, pick=mid in picks,
                 insts=m.get("instances", 0))
        for k in ("print", "print_ok", "print_note", "slice"):
            if k in m:
                d[k] = m[k]
        data.append(d)
    count = {k: sum(1 for m in doc["models"] if m["kind"] == k) for k in KIND_LABEL}
    kinds = (f'<button type="button" role="radio" aria-checked="true" data-kind="all">All <small>{len(doc["models"])}</small></button>'
             + "".join(f'<button type="button" role="radio" aria-checked="false" data-kind="{k}">{esc(l)} <small>{count[k]}</small></button>'
                       for k, l in KIND_LABEL.items()))
    chips = '<button type="button" class="gl-chip" aria-pressed="true" data-cat="">All categories</button>' + "".join(
        f'<button type="button" class="gl-chip {"c-orange" if c["kind"] == "print" else "c-teal"}" aria-pressed="false" '
        f'data-cat="{esc(c["id"])}" data-kind="{c["kind"]}"><span class="k"></span>{esc(c["label"])} '
        f'<small>{sum(1 for m in doc["models"] if m["category"] == c["id"])}</small></button>' for c in doc["categories"])
    js = json.dumps({"models": data, "spp": doc["render"]["spp"], "slicer": doc["slicer"], "gh": GH},
                    ensure_ascii=False, separators=(",", ":")).replace("</", "<\\/")
    return {"gallery_cards": "\n".join(cards), "gallery_json": js, "gallery_kinds": kinds, "gallery_chips": chips,
            "gallery_count": str(len(doc["models"])), "gallery_spp": str(doc["render"]["spp"]),
            "gallery_slicer": esc(doc["slicer"]), "n_print": count["print"], "n_model": count["model"]}


# ============================================================================== compare page
# site/compare.html: data from site/compare.data.json (site/make_compare.py, real runs) and
# site/compare.capabilities.json (hand-written rows, each Sculta cell with its evidence).
COMPARE_DATA = HERE / "compare.data.json"
COMPARE_CAPS = HERE / "compare.capabilities.json"
ARMS = ("codesculpt", "sculta", "blender")
ARM_COLOR = {"codesculpt": "orange", "sculta": "teal", "blender": "magenta"}
VERDICT = {"yes": ("yes", "also in Sculta"), "partial": ("partial", "partial"), "no": ("no", "not in Sculta")}
COMPARE_ASSETS = {"logo.svg": "bench/maker_assets/logo.svg", "broken.stl": "bench/maker_assets/broken.stl"}

# The "For agents" strip (landing page and playground): files an agent reads, and a setup prompt to paste.
AGENT_PROMPT = (
    "Set up CodeSculpt (code-first 3D modelling: model, view, render and print) for me:\n"
    "1. Install it: `brew install AmChuri/codesculpt/codesculpt` (macOS, Linux) or `npm install -g codesculpt` (any OS, Node 18+).\n"
    "2. Connect its MCP server to Claude Code: `mkdir -p ~/3d && claude mcp add -s user codesculpt -- "
    "\"$(command -v codesculpt-mcp)\" --root \"$HOME/3d\" --terse`\n"
    "3. Read https://raw.githubusercontent.com/AmChuri/codesculpt/main/SKILL.md before you write a script, "
    "then check the install with `codesculpt version`.\n"
    "Full runbook: https://raw.githubusercontent.com/AmChuri/codesculpt/main/docs/agent-setup.md")
AGENT_FILES = [("llms.txt", "llms.txt"), ("SKILL.md", "SKILL.md"), ("grammar/codesculpt_pipe.gbnf", "grammar/codesculpt_pipe.gbnf")]


def agents_strip(root: str, compact: bool = False) -> str:
    links = [
        (f"{root}llms.txt", "llms.txt", "index of the docs for language models"),
        (f"{root}SKILL.md", "SKILL.md", "agent skill: the language, recipes, fixes"),
        (f"{root}grammar/codesculpt_pipe.gbnf", "codesculpt_pipe.gbnf", "grammar for constrained decoding"),
        (f"{root}docs/agent-setup.html", "agent-setup", "a runbook your agent follows"),
        (f"{root}docs/agent-setup.html#4-wire-up-the-mcp-server-if-requested", "MCP setup", "eval, inspect, tx, export"),
    ]
    items = "".join(f'<li><a href="{esc(h)}"><code>{esc(n)}</code><span>{esc(d)}</span></a></li>' for h, n, d in links)
    cls = "agents compact" if compact else "agents"
    return (f'<aside class="{cls}" data-agents aria-label="For agents">'
            f'<div class="agents-head"><p class="kicker">For agents</p>'
            f'<p class="agents-lede">Give your coding agent the files it reads, or paste one prompt that installs CodeSculpt, '
            f'connects the MCP server and loads the skill.</p></div>'
            f'<ul class="agents-links">{items}</ul>'
            f'<div class="agents-act"><button class="btn small primary" type="button" data-copy-prompt="{esc(AGENT_PROMPT)}">'
            f'<svg viewBox="0 0 24 24" aria-hidden="true"><rect x="8" y="8" width="12" height="12" rx="2"/><path d="M16 8V5a1 1 0 0 0-1-1H5a1 1 0 0 0-1 1v10a1 1 0 0 0 1 1h3"/></svg>'
            f'Copy setup prompt</button></div>'
            f'<details class="agents-prompt"><summary>Show the prompt</summary><pre>{esc(AGENT_PROMPT)}</pre></details>'
            f'<script src="{root}static/agents.js" defer></script></aside>')


def gh_blob(path: str) -> str:
    return f"{GH}/blob/main/{path}"


def fmt_num(v, unit: str) -> str:
    if v is None:
        return "n/a"
    if unit == "tokens":
        return f"{v:,}"
    if unit == "ms":
        return f"{v:,.1f} ms" if v < 100 else f"{v:,.0f} ms"
    if unit == "MB":
        return f"{v:,.1f} MB"
    return f"{v:g}"


def metric_html(m: dict, versions: dict) -> str:
    import math
    vals = m["values"]
    arms = [a for a in ARMS if a in vals]
    frac = m.get("frac")
    present = [vals[a] for a in arms if vals[a] is not None]
    mx = (m.get("total") if frac else max(present)) or 1
    lmx = math.log10(max(mx, 10))
    src, js = gh_blob(m["src"]), gh_blob(m["json"])
    rows = []
    for a in arms:
        v, note = vals[a], m.get("notes", {}).get(a, "")
        who = versions[a]
        if v is None:
            fill = '<span class="track na"></span>'
            num = f'<a class="num" href="{src}" rel="noopener">n/a</a>'
        else:
            lin = 100 * v / mx
            lg = 100 * math.log10(max(v, 1)) / lmx if not frac else lin
            zero = " zero" if v == 0 else ""
            fill = (f'<span class="track"><span class="fill{zero}" style="--lin:{max(lin, 0.4) if v else 0:.2f}%;'
                    f'--log:{max(lg, 0.4) if v else 0:.2f}%"></span></span>')
            label = f'{v}/{m["total"]}' if frac else fmt_num(v, m["unit"])
            num = f'<a class="num" href="{src}" rel="noopener">{esc(label)}</a>'
        rows.append(f'<div class="mbar c-{ARM_COLOR[a]}"><span class="who">{esc(who)}</span>{fill}{num}'
                    + (f'<a class="mnote" href="{src}" rel="noopener">{esc(note)}</a>' if note else "") + '</div>')
    base = "; ".join(f"{v}" for v in m.get("baseline", {}).values())
    host = f'<dt>Machine</dt><dd>{esc(m["host"])}</dd>' if m.get("host") else ""
    return (f'<article class="panel metric{" haslog" if m.get("log") else ""}" id="m-{esc(m["id"])}">'
            f'<header><h3>{esc(m["label"])}</h3><span class="better">{esc(m["better"])} is better</span></header>'
            f'<div class="mbars">{"".join(rows)}</div>'
            f'<details class="mdetail"><summary>baseline · spread · runs · source</summary><dl>'
            f'<dt>Baseline</dt><dd>{esc(base)}</dd><dt>Spread</dt><dd>{esc(m["spread"])}</dd>'
            f'<dt>Runs</dt><dd>{esc(m["runs"])}</dd>{host}'
            f'<dt>Source</dt><dd><a href="{src}" rel="noopener">{esc(m["src"])}</a> · <a href="{js}" rel="noopener">.json</a></dd>'
            f'</dl></details></article>')


SCULTA_BLOB = "https://github.com/wrong-nebula/sculta/blob/"


def evidence_html(e: str, ref: str) -> str:
    m = re.match(r"^([\w./-]+\.\w+):(\d+)(?:-(\d+))?(.*)$", e)
    if not m:
        return f"<li><code>{esc(e)}</code></li>"
    path, a, b, rest = m.groups()
    anchor = f"#L{a}" + (f"-L{b}" if b else "")
    return (f'<li><a href="{SCULTA_BLOB}{ref}/{esc(path)}{anchor}" rel="noopener"><code>{esc(path)}:{a}{"-" + b if b else ""}</code></a>'
            f'{esc(rest)}</li>')


def example_html(ex: str, root: str = "") -> str:
    if re.fullmatch(r"[\w-]+\.html(#[\w=-]+)?", ex):
        return f'<a class="cap-link" href="{esc(ex)}"><code>{esc(ex)}</code></a>'
    first = ex.split()[0]
    lines = ex.split("\n")
    hl = "\n".join(hl_shell_line(l) if first in ("codesculpt", "claude", "npx") else hl_pipe_line(l) for l in lines)
    return f'<pre class="cap-ex"><code>{hl}</code></pre>'


def caps_html(caps: dict, doc_ids: dict, pages: set) -> str:
    ref = caps["sculta_ref"].split()[1]
    rows = []
    for r in caps["rows"]:
        if not r.get("evidence"):
            sys.exit(f"compare.capabilities.json: row {r['id']} has no Sculta evidence")
        if r["sculta"] not in VERDICT:
            sys.exit(f"compare.capabilities.json: row {r['id']}: verdict must be yes, partial or no")
        d = r["docs"]
        if d.startswith("docs/"):
            slug, _, anchor = d[5:].partition("#")
            slug = slug.removesuffix(".html")
            if slug not in doc_ids or (anchor and anchor not in doc_ids[slug]):
                sys.exit(f"compare.capabilities.json: row {r['id']}: no such docs page or heading {d}")
        elif d.split("#")[0] not in pages:
            sys.exit(f"compare.capabilities.json: row {r['id']}: unknown page {d}")
        cls, word = VERDICT[r["sculta"]]
        ev = "".join(evidence_html(e, ref) for e in r["evidence"])
        rows.append(
            f'<tr id="cap-{esc(r["id"])}"><th scope="row">{esc(r["feature"])}</th>'
            f'<td class="cs" data-label="CodeSculpt"><p>{esc(r["codesculpt"])}</p>{example_html(r["example"])}'
            f'<a class="cap-docs" href="{esc(d)}">Docs →</a></td>'
            f'<td class="sc" data-label="Sculta 0.4.x"><span class="verdict {cls}">{word}</span><p>{esc(r["sculta_note"])}</p>'
            f'<details class="ev"><summary>Evidence</summary><ul>{ev}</ul></details></td></tr>')
    return ('<div class="cap-wrap"><table class="cap"><caption class="sr">CodeSculpt and Sculta features</caption>'
            '<thead><tr><th scope="col">Feature</th><th scope="col">CodeSculpt</th><th scope="col">Sculta 0.4.x</th></tr></thead>'
            f'<tbody>{"".join(rows)}</tbody></table></div>')


def plate_card(p: dict) -> str:
    ok = p["verdict"] == "pass"
    badge = '<span class="badge ok">PASS</span>' if ok else '<span class="badge flag">FLAGGED</span>'
    code = "\n".join(hl_pipe_line(l) for l in p["code"].rstrip("\n").split("\n"))
    out = "\n".join(hl_output_line(l) for l in p["output"].split("\n"))
    light, dark = p["renders"]["light"], p["renders"]["dark"]
    li, di = "static/compare/" + Path(light).name, "static/compare/" + Path(dark).name
    return (f'<article class="panel plate" id="plate-{esc(p["id"])}">'
            f'<div class="ph"><img data-light="{li}" data-dark="{di}" src="{li}" width="480" height="360" '
            f'alt="{esc(p["title"])}, studio render by codesculpt" loading="lazy" decoding="async"></div>'
            f'<div class="pinfo"><div class="pt"><h3>{esc(p["title"])}</h3>{badge}</div>'
            f'<p class="what">{esc(p["what"])}</p>'
            + (f'<p class="meas"><a href="compare.data.json">{esc(p["measured"])}</a></p>' if p.get("measured") else "")
            + f'<a class="pl-a" href="compare.data.json"><pre class="pline">{hl_output_line(p["print"])}</pre></a>'
            f'<details class="pscript"><summary>Script and output</summary>'
            f'<pre class="pcode"><code>{code}</code></pre>'
            f'<pre class="pcmd">{hl_shell_line("$ " + p["cmd"])}\n{out}</pre>'
            f'<a href="{gh_blob(p["script"])}" rel="noopener">{esc(p["script"])} ↗</a></details></div></article>')


def profiles_card(pr: dict) -> str:
    badge = {"pass": '<span class="badge ok">PASS</span>', "flag": '<span class="badge flag">FLAGGED</span>'}
    rows = "".join(
        f'<tr><th scope="row"><code>{esc(c["profile"])}</code></th><td>{badge[c["verdict"]]}</td>'
        f'<td class="pl"><a href="compare.data.json"><code>{esc(c["print"])}</code></a></td></tr>' for c in pr["checks"])
    code = "\n".join(hl_pipe_line(l) for l in pr["code"].rstrip("\n").split("\n"))
    li = "static/compare/" + Path(pr["renders"]["light"]).name
    di = "static/compare/" + Path(pr["renders"]["dark"]).name
    return (f'<article class="panel plate wide" id="plate-{esc(pr["id"])}">'
            f'<div class="ph"><img data-light="{li}" data-dark="{di}" src="{li}" width="480" height="360" '
            f'alt="Flared dish, studio render by codesculpt" loading="lazy" decoding="async"></div>'
            f'<div class="pinfo"><div class="pt"><h3>{esc(pr["title"])}</h3></div><p class="what">{esc(pr["what"])}</p>'
            f'<div class="table-wrap"><table class="ptable"><thead><tr><th scope="col">--print</th><th scope="col">Result</th>'
            f'<th scope="col">PRINT line</th></tr></thead><tbody>{rows}</tbody></table></div>'
            f'<details class="pscript"><summary>Script</summary><pre class="pcode"><code>{code}</code></pre>'
            f'<a href="{gh_blob(pr["script"])}" rel="noopener">{esc(pr["script"])} ↗</a></details></div></article>')


def slice_card(sl: dict, script: str, plate: dict | None) -> str:
    slots = "".join(
        f'<li><span class="sw" style="background:{esc(s["colour"])}"></span>slot {s["slot"]} · {esc(s["type"])} '
        f'<code>{esc(s["colour"])}</code><a href="compare.data.json"><b>{s["grams"]:.2f} g</b></a></li>' for s in sl["slots"])
    img = ""
    if plate:
        li = "static/compare/" + Path(plate["renders"]["light"]).name
        di = "static/compare/" + Path(plate["renders"]["dark"]).name
        img = (f'<div class="ph"><img data-light="{li}" data-dark="{di}" src="{li}" width="480" height="360" '
               f'alt="Two-colour name tag, studio render by codesculpt" loading="lazy" decoding="async"></div>')
    big = [("print time", sl["time"]), ("filament", f'{sl["grams"]:.2f} g'), ("colour changes", str(sl["colour_changes"])),
           ("layers", str(sl["layers"]))]
    tiles = "".join(f'<li><a href="compare.data.json"><b>{esc(v)}</b></a><span>{esc(k)}</span></li>' for k, v in big)
    return (f'<article class="panel plate wide slice" id="plate-slice">{img}<div class="pinfo">'
            f'<div class="pt"><h3>Sliced: the two-colour tag</h3><span class="badge ok">SLICED</span></div>'
            f'<p class="what">{esc(sl["printer"])} · {esc(sl["process"])} · OrcaSlicer, run headless by '
            f'<code>codesculpt slice</code> in <a href="compare.data.json">{sl["wall_s"]:g} s</a>. '
            f'Flush and prime tower: <a href="compare.data.json">{sl["flush_g"]:g} g</a>.</p>'
            f'<ul class="stiles">{tiles}</ul><ul class="slots">{slots}</ul>'
            f'<pre class="pcmd">{hl_shell_line("$ " + sl["cmd"].replace(" --json", ""))}\n{esc(sl["summary"])}</pre>'
            f'<a class="plink" href="{gh_blob(script)}" rel="noopener">{esc(script)} ↗</a></div></article>')


def kb(n: int) -> str:
    return f"{n / 1024:.0f} KB" if n < 1e6 else f"{n / 1e6:.1f} MB"


def pipeline_html(pl: dict) -> str:
    st = pl
    stages = [
        ("Script", "A few lines of CodeSculpt. Units, parts, colours.",
         "", [hl_pipe_line(l) for l in st["script"]["lines"]], f'{st["script"]["n_lines"]} lines, {st["script"]["bytes"]} bytes'),
        ("Eval and the watertight gate", "--strict stops on any open or non-manifold part: WT=ok NM=0 B=0 or an error.",
         st["eval"]["cmd"], [hl_output_line(l) for l in st["eval"]["out"]], ""),
        ("Print check", "Overhangs, bridges, thin walls, bed fit, floating parts, filament slots.",
         st["check"]["cmd"], [hl_output_line(l) for l in st["check"]["out"]], ""),
        ("Export", "Slicer project, 3MF, GLB, STEP, an offline viewer and a studio photo from one run.",
         st["export"]["cmd"], [hl_output_line(l) for l in st["export"]["out"]],
         " · ".join(f'{f["name"]} {kb(f["bytes"])}' for f in st["export"]["files"])),
        ("Slice", "OrcaSlicer, headless, in a private data folder: time and grams per filament.",
         st["slice"]["cmd"], [esc(st["slice"]["out"][0])] if st["slice"]["out"] else [], ""),
        ("Print", "The G-code project goes to the printer (here: a Bambu Lab A1 profile).",
         "", [esc(l) for l in st["slice"]["out"][1:]], f'tag.gcode.3mf {kb(st["slice"]["gcode_bytes"])}'),
    ]
    out = []
    for i, (title, what, cmd, lines, foot) in enumerate(stages, 1):
        c = f'{hl_shell_line("$ " + cmd)}\n' if cmd else ""
        out.append(f'<li class="stage"><div class="sn" aria-hidden="true">{i}</div><div class="sb"><h3>{esc(title)}</h3>'
                   f'<p>{esc(what)}</p><pre class="sout">{c}{chr(10).join(lines)}</pre>'
                   + f'<p class="sfoot"><a href="compare.data.json">{esc(foot) if foot else "output recorded in compare.data.json"}</a></p>'
                   + '</div></li>')
    return f'<ol class="stages">{"".join(out)}</ol>'


def limits_html(lim: dict) -> str:
    out = []
    for it in lim["items"]:
        ev = []
        for e in it["evidence"]:
            path, _, line = e.partition(":")
            a = line.split("-")[0]
            ev.append(f'<a href="{gh_blob(path)}{"#L" + a if a else ""}" rel="noopener"><code>{esc(e)}</code></a>')
        run = ""
        if it.get("run") == "loft":
            r = lim["loft"]
            run = (f'<pre class="sout">{hl_shell_line("$ " + r["cmd"])}\n{hl_output_line(r["print"])}</pre>'
                   f'<p class="sfoot"><a href="{gh_blob(r["script"])}" rel="noopener">{esc(r["script"])} ↗</a></p>')
        out.append(f'<li class="panel limit" id="limit-{esc(it["id"])}"><h3>{esc(it["title"])}</h3><p>{esc(it["text"])}</p>{run}'
                   + (f'<p class="lev">See {" · ".join(ev)}</p>' if ev else "") + '</li>')
    return f'<ul class="limits">{"".join(out)}</ul>'


def compare_parts(out: Path, doc_ids: dict) -> dict:
    if not COMPARE_DATA.exists():
        sys.exit("site/compare.data.json is missing: run python3 site/make_compare.py")
    d = json.loads(COMPARE_DATA.read_text(encoding="utf-8"))
    caps = json.loads(COMPARE_CAPS.read_text(encoding="utf-8"))
    (out / "static/compare").mkdir(parents=True, exist_ok=True)
    for p in d["plates"] + [d["profiles"]]:
        for bg in ("light", "dark"):
            src = ROOT / p["renders"][bg]
            if not src.exists():
                sys.exit(f"compare: missing render {p['renders'][bg]} (python3 site/make_compare.py)")
            shutil.copy2(src, out / "static/compare" / src.name)
    shutil.copy2(COMPARE_DATA, out / "compare.data.json")
    v = d["maker"]["versions"]
    versions = {"codesculpt": "CodeSculpt " + v["codesculpt"].split()[-1], "sculta": "Sculta " + v["sculta"].split()[-1],
                "blender": "Blender " + v["blender"].split()[1] + " bpy"}
    metrics = "\n".join(metric_html(m, versions) for m in d["headline"])
    plates = "\n".join(plate_card(p) for p in d["plates"])
    tag = next((p for p in d["plates"] if p["script"].endswith("name-tag-2colour.sculpt")), None)
    mk, cn = d["maker"], d["canonical"]
    host = "an Apple-silicon Mac" if mk["host"].startswith("Darwin") and "arm64" in mk["host"] else mk["host"]
    src = d["sources"]
    measured = (
        f'<dl class="howto">'
        f'<dt>Machine</dt><dd>{esc(host)} ({esc(mk["host"])}), on battery with other apps running: load average '
        f'{mk["load_avg"][0]} at the start of the maker run, {cn["load_avg"][0]} for the canonical run.</dd>'
        f'<dt>Date</dt><dd>{esc(mk["date"])} (benchmarks); this page\'s checks {esc(d["generated"])} with {esc(d["binary"])}.</dd>'
        f'<dt>Versions</dt><dd>{esc(v["codesculpt"])}; {esc(v["sculta"])} at the fork commit {esc(mk["sculta_commit"] or "")}; {esc(v["blender"])}.</dd>'
        f'<dt>Time</dt><dd>Wall clock of the whole process (start, script, export), median of {mk["repeat"]} runs per task; '
        f'the 100-hole plate is the in-process time the CLI prints, median of 5.</dd>'
        f'<dt>Tokens</dt><dd>Exact <code>{esc(mk["token_method"])}</code> counts of each reference script as written, '
        f'helper modules included.</dd>'
        f'<dt>Checks</dt><dd>Maker tasks: dimensions within 0.1 mm, watertight, measured fit, colours, IoU against an '
        f'arm-neutral reference mesh; slicing with OrcaSlicer (Bambu Lab A1, 0.20 mm, PLA). Canonical tasks: '
        f'<code>bench/verify.py</code> against <code>bench/ref_meshes/</code>.</dd></dl>'
        f'<div class="code"><pre><code>{hl_shell_line("python3 -I bench/three_way.py              # maker: " + src["maker"])}\n'
        f'{hl_shell_line("python3 -I bench/canonical_three_way.py    # canonical: " + src["canonical"])}\n'
        f'{hl_shell_line("python3 bench/csg_bench.py --baseline <sculta> --reps 5 --json out.json")}\n'
        f'{hl_shell_line("python3 site/make_compare.py               # this page: print checks, renders, slice")}</code></pre></div>'
        f'<p class="caption">Runners: <a href="{gh_blob(src["maker_runner"])}" rel="noopener">bench/three_way.py</a>, '
        f'<a href="{gh_blob(src["canonical_runner"])}" rel="noopener">bench/canonical_three_way.py</a>, '
        f'<a href="{gh_blob(src["csg_runner"])}" rel="noopener">bench/csg_bench.py</a>, '
        f'<a href="{gh_blob("site/make_compare.py")}" rel="noopener">site/make_compare.py</a>; '
        f'how to run them: <a href="{gh_blob("bench/README.md")}" rel="noopener">bench/README.md</a>.</p>')

    # the task picker's data: scripts, numbers and the two files the maker scripts read
    assets = {}
    for name, path in COMPARE_ASSETS.items():
        raw = (ROOT / path).read_bytes()
        mime = "model/stl" if name.endswith(".stl") else "application/octet-stream"
        assets[name] = raw.decode("utf-8") if name.endswith(".svg") else \
            f"data:{mime};base64,{base64.b64encode(raw).decode('ascii')}"
    js = json.dumps({"tasks": d["tasks"], "helpers": d["helpers"], "versions": versions, "assets": assets,
                     "src": {"maker": gh_blob(src["maker_md"]), "canonical": gh_blob(src["canonical_md"]),
                             "maker_py": gh_blob(src["maker_py"]), "canonical_py": gh_blob(src["canonical_py"])}},
                    ensure_ascii=False, separators=(",", ":")).replace("</", "<\\/")
    chips = []
    for t in d["tasks"]:
        hid = "" if t["suite"] == "maker" else " hidden"
        chips.append(f'<button type="button" class="tchip" data-task="{esc(t["id"])}" data-suite="{t["suite"]}" '
                     f'aria-pressed="false"{hid}>{esc(t["title"])}</button>')
    n_maker = sum(1 for t in d["tasks"] if t["suite"] == "maker")
    return {
        "compare_json": js, "cmp_chips": "".join(chips), "cmp_n_maker": str(n_maker),
        "cmp_n_canonical": str(len(d["tasks"]) - n_maker),
        "cmp_metrics": metrics, "cmp_measured": measured,
        "cmp_caps": caps_html(caps, doc_ids, {"playground.html", "gallery.html", "index.html", "compare.html"}),
        "cmp_sculta_ref": esc(caps["sculta_ref"]),
        "cmp_plates": plates, "cmp_profiles": profiles_card(d["profiles"]),
        "cmp_slice": slice_card(d["slice"], d["script"], tag),
        "cmp_pipeline": pipeline_html(d["pipeline"]), "cmp_limits": limits_html(d["limits"]),
        "cmp_maker_md": gh_blob(src["maker_md"]), "cmp_canonical_md": gh_blob(src["canonical_md"]),
        "cmp_csg_md": gh_blob(src["csg_md"]), "cmp_maker_py": gh_blob(src["maker_py"]),
        "cmp_generated": esc(d["generated"]), "cmp_binary": esc(d["binary"]), "cmp_bench_date": esc(mk["date"]),
        "cmp_data_src": gh_blob("site/compare.data.json"), "cmp_caps_src": gh_blob("site/compare.capabilities.json"),
        "cmp_parts_src": f"{GH}/tree/main/{d['parts_dir']}",
    }


# ============================================================================== pages
def fill(template: str, values: dict, name: str) -> str:
    def repl(m):
        k = m.group(1)
        if k not in values:
            sys.exit(f"{name}: unknown placeholder {{{{{k}}}}}")
        return str(values[k])
    return re.sub(r"\{\{([a-z_]+)\}\}", repl, template)


def docs_nav(pages, current: str | None) -> str:
    out, group = [], None
    for p in pages:
        if p["group"] != group:
            if group is not None:
                out.append("</ul>")
            group = p["group"]
            out.append(f'<h2 class="dgroup">{esc(group)}</h2><ul class="dlist">')
        cur = p["slug"] == current
        aria = ' aria-current="page"' if cur else ""
        a = f'<a href="{p["slug"]}.html"{aria}>{esc(p["short"])}</a>'
        if cur:
            subs = "".join(f'<li><a href="#{h[1]}">{strip_tags_html(h[2])}</a></li>' for h in p["headings"] if h[0] == 2)
            a += f'<ul class="dsub">{subs}</ul>' if subs else ""
        out.append(f"<li>{a}</li>")
    out.append("</ul>")
    return "".join(out)


def strip_tags_html(h: str) -> str:
    return esc(strip_tags(h))


def toc(page) -> str:
    items = "".join(f'<li class="l{h[0]}"><a href="#{h[1]}">{strip_tags_html(h[2])}</a></li>'
                    for h in page["headings"] if h[0] in (2, 3))
    return f'<h2>On this page</h2><ul>{items}</ul>' if items else ""


def build(out: Path) -> dict:
    pkg = json.loads((ROOT / "package.json").read_text())
    version = pkg["version"]
    if out.exists():
        shutil.rmtree(out)
    out.mkdir(parents=True)
    (out / "docs").mkdir()

    # static files, brand kit, WASM engine
    shutil.copytree(HERE / "static", out / "static")
    (out / "brand" / "fonts").mkdir(parents=True)
    shutil.copy2(ROOT / "assets/brand/tokens.css", out / "brand/tokens.css")
    for f in (ROOT / "assets/brand/fonts").iterdir():
        if f.suffix in (".woff2", ".txt"):
            shutil.copy2(f, out / "brand/fonts" / f.name)
    shutil.copy2(ROOT / "assets/brand/logo/icon.svg", out / "static/icon.svg")
    shutil.copy2(ROOT / "assets/social-card.png", out / "static/social-card.png")
    (out / "wasm").mkdir()
    shutil.copy2(ROOT / "wasm/codesculpt.wasm", out / "wasm/codesculpt.wasm")
    (out / "lib").mkdir()
    shutil.copy2(ROOT / "lib/edge.mjs", out / "lib/edge.mjs")
    for src, dest in AGENT_FILES:  # the "For agents" links
        (out / dest).parent.mkdir(parents=True, exist_ok=True)
        shutil.copy2(ROOT / src, out / dest)

    common = {"version": esc(version), "gh": GH, "year": "2026"}
    data = banner_data()
    ex_json = examples_json()

    def page(tpl: str, dest: str, root: str, current: str, title: str, desc: str, extra: dict, css: str = ""):
        t = (HERE / tpl).read_text(encoding="utf-8")
        vals = dict(common, head=head(root, css), header=header(root, current), footer=footer(root, version),
                    social=social(title, desc, dest.replace("index.html", "")), title=esc(title), desc=esc(desc), root=root)
        vals.update(extra)
        (out / dest).write_text(fill(t, vals, tpl), encoding="utf-8")

    gp = gallery_parts(out)
    pages, broken = render_docs()
    doc_ids = {p["slug"]: {h[1] for h in p["headings"]} for p in pages}
    cp = compare_parts(out, doc_ids)
    page("compare.html", "compare.html", "", "compare", "CodeSculpt compared with Sculta and Blender",
         "The same print tasks in CodeSculpt, Sculta and Blender bpy: scripts, tokens, time, slicing and colour, "
         "print checks of real test parts, and what CodeSculpt adds to Sculta. Every number links to its source.",
         dict(cp, **story_parts(data["stats"])), "compare.css")
    sp = story_parts(data["stats"])
    page("index.html", "index.html", "", "home", "CodeSculpt: code-first 3D modelling for LLM agents and makers",
         f"A {sp['story_mb']} 3D modeller made for AI agents. A few lines of code become a watertight model, an offline 3D "
         "viewer, studio renders, GLB, STEP and STL files, and a print-checked multi-colour project. "
         f"{sp['story_tokens']} fewer tokens and {sp['story_speed']} faster than Blender bpy on a 7-task print benchmark. "
         "CLI, MCP server and WebAssembly.",
         dict(landing_parts(data, version), gallery_count=gp["gallery_count"], gallery_n_print=gp["n_print"],
              gallery_n_model=gp["n_model"], agents_strip=agents_strip("")))
    page("playground.html", "playground.html", "", "playground", "CodeSculpt playground",
         "Write a CodeSculpt script and see the 3D model live in your browser. Download STL, 3MF, Bambu Studio projects, GLB and OBJ.",
         {"examples_json": ex_json, "agents_strip": agents_strip("", compact=True)}, "playground.css")
    page("gallery.html", "gallery.html", "", "gallery", "CodeSculpt gallery: model, view, render and print",
         f"{gp['gallery_count']} short CodeSculpt scripts: {gp['n_print']} everyday things to 3D print (print-checked and sliced) "
         f"and {gp['n_model']} 3D models for games, product design, architecture, art and machines. "
         "Open any of them in the playground or download STL, 3MF, GLB and OBJ.", gp, "gallery.css")
    page("selftest.html", "selftest.html", "", "", "CodeSculpt playground self-test",
         "Runs every playground example through the WebAssembly engine and checks the exports.",
         {"examples_json": ex_json, "gallery_json": gp["gallery_json"]}, "playground.css")

    for p in pages:
        page("docs.html", f"docs/{p['slug']}.html", "../", "docs", f"{p['title']} · CodeSculpt docs", p["desc"] or p["title"],
             {"doc_nav": docs_nav(pages, p["slug"]), "doc_body": p["body"], "doc_toc": toc(p),
              "doc_src": f"{GH}/blob/main/{p['src']}", "doc_src_name": esc(p["src"])})
    cards = "".join(f'<a class="panel dcard" href="{p["slug"]}.html"><span class="g">{esc(p["group"])}</span>'
                    f'<h2>{esc(p["title"])}</h2><p>{esc(p["desc"])}</p></a>' for p in pages)
    idx_body = ('<h1>Documentation</h1><p class="lead">Guides and references for CodeSculpt, rendered from the '
                f'<a href="{GH}/tree/main/docs" rel="noopener">docs</a> folder of the repository. '
                'New here? Start with the <a href="maker-quickstart.html">maker quickstart</a> or try the '
                '<a href="../playground.html">playground</a>.</p>'
                f'<div class="dcards">{cards}</div>')
    page("docs.html", "docs/index.html", "../", "docs", "CodeSculpt docs",
         "Guides and references for CodeSculpt: maker quickstart, printing and sharing, maker toolkit, language, CLI, agent setup.",
         {"doc_nav": docs_nav(pages, None), "doc_body": idx_body, "doc_toc": "",
          "doc_src": f"{GH}/tree/main/docs", "doc_src_name": "docs/"})
    (out / "docs/search.json").write_text(json.dumps(search_index(pages), ensure_ascii=False, separators=(",", ":")),
                                          encoding="utf-8")
    t404 = (HERE / "404.html").read_text(encoding="utf-8")
    vals = dict(common, head=head(BASE_PATH), header=header(BASE_PATH, ""), footer=footer(BASE_PATH, version), root=BASE_PATH)
    (out / "404.html").write_text(fill(t404, vals, "404.html"), encoding="utf-8")
    (out / ".nojekyll").write_text("")
    return {"pages": len(pages), "broken": broken}


LOCAL_PATH = re.compile(r"(?<![A-Za-z0-9_.-])(/Users/(?!(?:user|username|yourname|example|Shared|runner)/)[A-Za-z0-9][\w.-]*/"
                        r"|/home/(?!(?:user|username|yourname|pi|runner|ubuntu|ci|dev)/)[A-Za-z0-9][\w.-]*/"
                        r"|[A-Z]:\\Users\\(?!(?:user|username|yourname|Public|Default)\\)[A-Za-z0-9])")


def scan_local_paths(out: Path) -> list[str]:
    bad = []
    for f in out.rglob("*"):
        if f.is_file() and f.suffix in (".html", ".js", ".mjs", ".css", ".json", ".svg", ".txt", ".md", ".gbnf"):
            m = LOCAL_PATH.search(f.read_text(encoding="utf-8", errors="ignore"))
            if m:
                bad.append(f"{f.relative_to(out)}: {m.group(0)}")
    return bad


def main() -> int:
    ap = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    ap.add_argument("--out", default=str(HERE / "_site"), help="output folder (default site/_site)")
    a = ap.parse_args()
    out = Path(a.out).resolve()
    res = build(out)
    bad = scan_local_paths(out)
    for b in bad:
        print(f"ERROR: local path in output: {b}", file=sys.stderr)
    files = [f for f in out.rglob("*") if f.is_file()]
    size = sum(f.stat().st_size for f in files)
    print(f"OK site: {len(files)} files, {size / 1e6:.1f} MB, {res['pages']} doc pages, "
          f"{len(res['broken'])} broken doc anchors -> {out.relative_to(ROOT) if out.is_relative_to(ROOT) else out.name}")
    return 1 if bad or res["broken"] else 0


if __name__ == "__main__":
    sys.exit(main())
