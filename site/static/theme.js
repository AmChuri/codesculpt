// Theme: follows the system until the toggle is used, then remembers the choice (localStorage,
// guarded: private windows and blocked storage just fall back to the system setting).
// Swaps images that come in two versions (data-light / data-dark) and tells listeners via a
// "cs-theme" event on document.
(function () {
  "use strict";
  var KEY = "cs-theme";
  var root = document.documentElement;
  var sys = window.matchMedia ? matchMedia("(prefers-color-scheme: dark)") : null;

  function stored() {
    try { var t = localStorage.getItem(KEY); return t === "dark" || t === "light" ? t : null; } catch (e) { return null; }
  }
  function store(t) {
    try { localStorage.setItem(KEY, t); } catch (e) { /* storage blocked: keep it for this page only */ }
  }
  function swapImages(t) {
    var imgs = document.querySelectorAll("img[data-light][data-dark]");
    for (var i = 0; i < imgs.length; i++) {
      var want = imgs[i].getAttribute(t === "dark" ? "data-dark" : "data-light");
      if (imgs[i].getAttribute("src") !== want) imgs[i].setAttribute("src", want);
    }
  }
  function label(t) {
    var btns = document.querySelectorAll("[data-theme-toggle]");
    for (var i = 0; i < btns.length; i++) {
      btns[i].setAttribute("aria-label", t === "dark" ? "Switch to the light theme" : "Switch to the dark theme");
      btns[i].setAttribute("aria-pressed", t === "dark" ? "true" : "false");
    }
  }
  function apply(t) {
    root.dataset.theme = t;
    swapImages(t);
    label(t);
    document.dispatchEvent(new CustomEvent("cs-theme", { detail: t }));
  }
  window.csTheme = {
    get: function () { return root.dataset.theme === "dark" ? "dark" : "light"; },
    set: function (t) { store(t); apply(t); },
    toggle: function () { this.set(this.get() === "dark" ? "light" : "dark"); }
  };
  apply(stored() || (sys && sys.matches ? "dark" : "light"));
  if (sys) {
    var onSys = function (e) { if (!stored()) apply(e.matches ? "dark" : "light"); };
    if (sys.addEventListener) sys.addEventListener("change", onSys); else if (sys.addListener) sys.addListener(onSys);
  }
  document.addEventListener("click", function (e) {
    var b = e.target.closest && e.target.closest("[data-theme-toggle]");
    if (b) window.csTheme.toggle();
  });
})();
