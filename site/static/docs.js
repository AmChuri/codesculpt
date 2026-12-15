// Docs pages: search (matches on this page are highlighted and stepped through; matching sections of
// every page are listed from docs/search.json), "On this page" scroll spy, and the mobile menu.
(function () {
  "use strict";
  var $ = function (id) { return document.getElementById(id); };
  var q = $("q"), box = $("dresults"), article = $("article"), count = $("dcount"), other = $("dother");
  var page = (location.pathname.split("/").pop() || "index.html").replace(/\.html$/, "");
  var hits = [], cur = -1, index = null, loading = null;

  function esc(s) { return String(s).replace(/&/g, "&amp;").replace(/</g, "&lt;").replace(/>/g, "&gt;").replace(/"/g, "&quot;"); }

  function clearMarks() {
    var marks = article.querySelectorAll("mark.hit");
    for (var i = 0; i < marks.length; i++) {
      var m = marks[i], p = m.parentNode;
      p.replaceChild(document.createTextNode(m.textContent), m);
      p.normalize();
    }
    hits = []; cur = -1;
  }

  function markPage(term) {
    clearMarks();
    if (term.length < 2) return;
    var low = term.toLowerCase();
    var walker = document.createTreeWalker(article, NodeFilter.SHOW_TEXT, {
      acceptNode: function (n) { return n.nodeValue.toLowerCase().indexOf(low) >= 0 && !n.parentNode.closest(".hd-anchor") ? NodeFilter.FILTER_ACCEPT : NodeFilter.FILTER_REJECT; }
    });
    var nodes = [];
    while (walker.nextNode()) nodes.push(walker.currentNode);
    nodes.forEach(function (node) {
      var text = node.nodeValue, lt = text.toLowerCase(), pos = 0, at, frag = document.createDocumentFragment();
      while ((at = lt.indexOf(low, pos)) >= 0) {
        frag.appendChild(document.createTextNode(text.slice(pos, at)));
        var m = document.createElement("mark");
        m.className = "hit"; m.textContent = text.slice(at, at + term.length);
        frag.appendChild(m); hits.push(m);
        pos = at + term.length;
      }
      frag.appendChild(document.createTextNode(text.slice(pos)));
      node.parentNode.replaceChild(frag, node);
    });
  }

  function go(step) {
    if (!hits.length) return;
    if (cur >= 0) hits[cur].classList.remove("cur");
    cur = (cur + step + hits.length) % hits.length;
    hits[cur].classList.add("cur");
    hits[cur].scrollIntoView({ block: "center", behavior: "smooth" });
    count.textContent = "This page: " + (cur + 1) + " of " + hits.length;
  }

  function loadIndex() {
    if (index) return Promise.resolve(index);
    if (!loading) {
      loading = fetch("search.json").then(function (r) { return r.json(); }).then(function (d) { index = d; return d; })
        .catch(function () { index = []; return index; });
    }
    return loading;
  }

  function snippet(text, term) {
    var i = text.toLowerCase().indexOf(term.toLowerCase());
    if (i < 0) return esc(text.slice(0, 110)) + (text.length > 110 ? "…" : "");
    var a = Math.max(0, i - 50), b = Math.min(text.length, i + term.length + 70);
    return (a ? "…" : "") + esc(text.slice(a, i)) + "<mark>" + esc(text.slice(i, i + term.length)) + "</mark>" + esc(text.slice(i + term.length, b)) + (b < text.length ? "…" : "");
  }

  function listSections(term) {
    if (term.length < 2) { other.innerHTML = ""; return; }
    loadIndex().then(function (idx) {
      if (q.value.trim() !== term) return;
      var low = term.toLowerCase(), res = [];
      idx.forEach(function (e) {
        var inH = e.h.toLowerCase().indexOf(low) >= 0, inX = e.x.toLowerCase().indexOf(low) >= 0;
        if (inH || inX) res.push({ e: e, score: (inH ? 2 : 0) + (e.p === page ? 0 : 1) });
      });
      res.sort(function (a, b) { return b.score - a.score; });
      other.innerHTML = res.slice(0, 12).map(function (r) {
        var e = r.e, href = (e.p === page ? "" : e.p + ".html") + (e.a ? "#" + e.a : "");
        return '<li><a href="' + esc(href || "#") + '"><span class="dpage">' + esc(e.t) + '</span> <b>' + esc(e.h) + "</b><small>" + snippet(e.x, term) + "</small></a></li>";
      }).join("") || '<li class="none">No sections match.</li>';
    });
  }

  var t = 0;
  function onInput() {
    var term = q.value.trim();
    box.hidden = term.length < 2;
    clearTimeout(t);
    t = setTimeout(function () {
      markPage(term);
      count.textContent = hits.length ? "This page: " + hits.length + " match" + (hits.length > 1 ? "es" : "") : "No matches on this page";
      listSections(term);
    }, 120);
  }
  if (q) {
    q.addEventListener("input", onInput);
    q.addEventListener("focus", loadIndex);
    q.addEventListener("keydown", function (e) {
      if (e.key === "Enter") { e.preventDefault(); go(e.shiftKey ? -1 : 1); }
      else if (e.key === "Escape") { q.value = ""; onInput(); q.blur(); }
    });
    $("dnext").addEventListener("click", function () { go(1); });
    $("dprev").addEventListener("click", function () { go(-1); });
    document.addEventListener("keydown", function (e) {
      var tag = (e.target.tagName || "").toLowerCase();
      if (e.key === "/" && tag !== "input" && tag !== "textarea" && !e.ctrlKey && !e.metaKey) {
        e.preventDefault(); openMenu(true); q.focus(); q.select();
      }
    });
    other.addEventListener("click", function () { openMenu(false); });
  }

  // scroll spy for "On this page"
  var links = Array.prototype.slice.call(document.querySelectorAll(".dtoc a, .dsub a"));
  var heads = links.map(function (a) { return document.getElementById(decodeURIComponent(a.getAttribute("href").slice(1))); });
  if ("IntersectionObserver" in window && heads.length) {
    var visible = new Set();
    var io = new IntersectionObserver(function (entries) {
      entries.forEach(function (en) { if (en.isIntersecting) visible.add(en.target); else visible.delete(en.target); });
      var top = null;
      heads.forEach(function (h) { if (h && visible.has(h) && (!top || h.getBoundingClientRect().top < top.getBoundingClientRect().top)) top = h; });
      if (!top) return;
      links.forEach(function (a, i) { a.classList.toggle("on", heads[i] === top); });
    }, { rootMargin: "-70px 0px -65% 0px" });
    heads.forEach(function (h) { if (h) io.observe(h); });
  }

  // mobile menu
  var menuBtn = document.querySelector("[data-docs-menu]"), side = $("dside");
  function openMenu(on) {
    if (!menuBtn || getComputedStyle(menuBtn.parentNode).display === "none") return;
    side.classList.toggle("open", on);
    menuBtn.setAttribute("aria-expanded", on ? "true" : "false");
    document.body.classList.toggle("menu-open", on);
  }
  if (menuBtn) {
    menuBtn.addEventListener("click", function () { openMenu(!side.classList.contains("open")); });
    side.addEventListener("click", function (e) { if (e.target.closest("nav a")) openMenu(false); });
    document.addEventListener("keydown", function (e) { if (e.key === "Escape" && side.classList.contains("open")) openMenu(false); });
  }
})();
