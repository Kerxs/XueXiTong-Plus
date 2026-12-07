// 学习通 PLUS website: scroll reveals and the latest release links.
// No third-party scripts. The only request is GitHub's public releases API (no token).
(function () {
  "use strict";
  document.documentElement.classList.remove("no-js");

  var REPO = "Kerxs/XueXiTong-Plus";
  var reduce = window.matchMedia("(prefers-reduced-motion: reduce)").matches;

  // ---------- reveal on scroll ----------
  var items = document.querySelectorAll(".reveal");
  if (reduce || !("IntersectionObserver" in window)) {
    items.forEach(function (el) { el.classList.add("in"); });
  } else {
    var io = new IntersectionObserver(function (entries) {
      entries.forEach(function (e) {
        if (e.isIntersecting) {
          e.target.classList.add("in");
          io.unobserve(e.target);
        }
      });
    }, { rootMargin: "0px 0px -12% 0px" });
    items.forEach(function (el) { io.observe(el); });
  }

  // ---------- latest release ----------
  var PATTERNS = {
    setup: /setup.*\.exe$/i,
    zip: /windows.*\.zip$/i,
    apk: /\.apk$/i
  };
  function mb(bytes) { return (bytes / 1048576).toFixed(1) + " MB"; }

  fetch("https://api.github.com/repos/" + REPO + "/releases/latest", { headers: { Accept: "application/vnd.github+json" } })
    .then(function (r) { if (!r.ok) throw new Error(r.status); return r.json(); })
    .then(function (rel) {
      var tag = rel.tag_name || "";
      document.querySelectorAll("[data-tag]").forEach(function (el) { el.textContent = tag; });
      if (rel.published_at) {
        var d = new Date(rel.published_at);
        document.querySelectorAll("[data-date]").forEach(function (el) {
          el.textContent = "，" + d.getFullYear() + " 年 " + (d.getMonth() + 1) + " 月 " + d.getDate() + " 日发布";
        });
      }
      var assets = rel.assets || [];
      document.querySelectorAll("[data-asset]").forEach(function (card) {
        var re = PATTERNS[card.getAttribute("data-asset")];
        var a = assets.filter(function (x) { return re.test(x.name); })[0];
        if (!a) return;           // keep the link to the release page
        var url = a.browser_download_url || "";
        if (url.indexOf("https://github.com/" + REPO + "/releases/download/") !== 0) return;
        card.href = url;
        var size = card.querySelector("[data-size]");
        if (size) size.textContent = mb(a.size);
        card.title = a.name;
      });
    })
    .catch(function () { /* offline or rate-limited: the cards keep linking to the release page */ });
})();
