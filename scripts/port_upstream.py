"""Replay an upstream Sculta branch (main..integrate, first-parent) onto CodeSculpt, one commit per step, renamed.
Usage: UPSTREAM_CLONE=~/work/projects/sculta python3 scripts/port_upstream.py [START_INDEX]
In the upstream clone, merge PRs onto a branch named `integrate` first (author of each PR tip is kept)."""
import re, subprocess, sys, os
SC = os.environ.get("UPSTREAM_CLONE", os.path.expanduser("~/work/projects/sculta")); CS = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
D = os.environ.get("PORT_DIR", "/tmp/codesculpt-port"); os.makedirs(D, exist_ok=True)
subs = [("raw.githubusercontent.com/wrong-nebula/sculta/", "raw.githubusercontent.com/AmChuri/codesculpt/"),
        ("github.com/wrong-nebula/sculta", "github.com/AmChuri/codesculpt"), ("wrong-nebula/sculta", "AmChuri/codesculpt"),
        ("sculta-3d", "codesculpt"), ("Sculta-Pipe", "CodeSculpt-Pipe"), ("Sculta-DSL", "CodeSculpt-DSL")]
ext = re.compile(r"(?<=[A-Za-z0-9_\-*])\.sculta(?![-\w])")
def ren(t):
    for a, b in subs: t = t.replace(a, b)
    t = ext.sub(".sculpt", t)
    return t.replace("SCULTA", "CODESCULPT").replace("Sculta", "CodeSculpt").replace("sculta", "codesculpt")
def git(cwd, *a, **k):
    return subprocess.run(["git", *a], cwd=cwd, capture_output=True, text=True, **k)
revs = git(SC, "rev-list", "--first-parent", "--reverse", "main..integrate").stdout.split()
START = int(sys.argv[1]) if len(sys.argv) > 1 else 0
for i, r in enumerate(revs):
    if i < START: continue
    subj = git(SC, "log", "-1", "--format=%s", r).stdout.strip()
    parents = git(SC, "log", "-1", "--format=%P", r).stdout.split()
    if len(parents) > 1:   # PR merge: author of the PR's tip, title from the PR branch
        tip = parents[1]
        author = git(SC, "log", "-1", "--format=%an <%ae>", tip).stdout.strip()
        n = re.search(r"#(\d+)", subj).group(1)
        title = subj
        body = f"Upstream PR wrong-nebula/sculta#{n}, merged into CodeSculpt."
    else:
        author = git(SC, "log", "-1", "--format=%an <%ae>", r).stdout.strip()
        title = subj; body = git(SC, "log", "-1", "--format=%b", r).stdout.strip()
    diff = git(SC, "diff", "--binary", f"{parents[0]}", r).stdout
    patch = os.path.join(D, f"{i:02d}.patch"); open(patch, "w").write(ren(diff))
    res = git(CS, "apply", "--index", patch)
    if res.returncode:
        git(CS, "reset", "-q", "--hard", "HEAD")
        res2 = git(CS, "apply", "--index", "--reject", patch)
        rej = subprocess.run("find . -name '*.rej' -not -path './target/*'", shell=True, cwd=CS, capture_output=True, text=True).stdout.split()
        print(f"STOP at {i} {title}: rejects {rej}"); sys.exit(1)
    msg = ren(title) + "\n\n" + ren(body)
    c = git(CS, "-c", "user.name=Amay", "commit", "-q", f"--author={author}", "-m", msg)
    print(f"{i:02d} ok  {ren(title)[:70]}  [{author.split(' <')[0]}]" if c.returncode == 0 else f"{i:02d} commit failed {c.stderr}")
