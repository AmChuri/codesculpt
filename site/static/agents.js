// "For agents" strip: copies the setup prompt (button data-copy-prompt) to the clipboard. Works without a
// secure context through a hidden textarea; the prompt is also shown under "Show the prompt".
(function () {
  "use strict";
  function copy(text) {
    if (navigator.clipboard && window.isSecureContext) return navigator.clipboard.writeText(text);
    return new Promise(function (resolve, reject) {
      var ta = document.createElement("textarea");
      ta.value = text; ta.setAttribute("readonly", ""); ta.style.position = "fixed"; ta.style.opacity = "0";
      document.body.appendChild(ta); ta.select();
      try { if (document.execCommand("copy")) resolve(); else reject(new Error("copy failed")); } catch (e) { reject(e); }
      document.body.removeChild(ta);
    });
  }
  document.querySelectorAll("[data-copy-prompt]").forEach(function (b) {
    if (b.dataset.bound) return;
    b.dataset.bound = "1";
    var label = b.lastChild && b.lastChild.nodeType === 3 ? b.lastChild : null;
    b.addEventListener("click", function () {
      copy(b.getAttribute("data-copy-prompt")).then(function () {
        if (label) label.nodeValue = "Copied";
        b.classList.add("done");
        setTimeout(function () { if (label) label.nodeValue = "Copy setup prompt"; b.classList.remove("done"); }, 1600);
      }, function () {
        var d = b.parentNode.querySelector(".agents-prompt");
        if (d) d.open = true;
        if (label) label.nodeValue = "Select the prompt below";
      });
    });
  });
})();
