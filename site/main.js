// 学习通 PLUS website: scroll reveals, the video player and the latest release links.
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

  // ---------- hero video: silent loop (not when the system asks for less motion) ----------
  // The silent preview skips the opening titles (black) and loops from the first product shot.
  var LOOP_FROM = 10;
  var hero = document.getElementById("hero-video");
  if (hero) {
    hero.addEventListener("loadedmetadata", function () { hero.currentTime = LOOP_FROM; });
    hero.addEventListener("ended", function () { hero.currentTime = LOOP_FROM; hero.play().catch(function () {}); });
  }
  if (hero && !reduce) {
    var start = function () { hero.play().catch(function () {}); };
    if ("IntersectionObserver" in window) {
      new IntersectionObserver(function (entries) {
        entries.forEach(function (e) { if (e.isIntersecting) start(); else hero.pause(); });
      }).observe(hero);
    } else {
      start();
    }
  }

  // ---------- full player with sound ----------
  var dialog = document.getElementById("player");
  var player = dialog && dialog.querySelector("video");
  function openPlayer() {
    if (!dialog || !player) return;
    if (hero) hero.pause();
    if (typeof dialog.showModal === "function") dialog.showModal();
    else dialog.setAttribute("open", "");
    player.currentTime = 0;
    player.muted = false;
    player.play().catch(function () {});
  }
  function closePlayer() {
    if (!dialog) return;
    player.pause();
    if (typeof dialog.close === "function") dialog.close();
    else dialog.removeAttribute("open");
    if (hero && !reduce) hero.play().catch(function () {});
  }
  document.querySelectorAll("[data-play]").forEach(function (b) { b.addEventListener("click", openPlayer); });
  if (dialog) {
    dialog.querySelector(".close").addEventListener("click", closePlayer);
    dialog.addEventListener("click", function (e) { if (e.target === dialog) closePlayer(); });
    dialog.addEventListener("cancel", function (e) { e.preventDefault(); closePlayer(); });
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
          el.textContent = " · " + d.getFullYear() + " 年 " + (d.getMonth() + 1) + " 月 " + d.getDate() + " 日发布";
        });
      }
      document.querySelectorAll("[data-version]").forEach(function (el) {
        el.textContent = tag + " · Windows 10/11 · Android 7+";
      });
      var assets = rel.assets || [];
      document.querySelectorAll("[data-asset]").forEach(function (card) {
        var re = PATTERNS[card.getAttribute("data-asset")];
        var a = assets.filter(function (x) { return re.test(x.name); })[0];
        if (!a) return;           // keep the link to the release page
        var url = a.browser_download_url || "";
        if (url.indexOf("https://github.com/" + REPO + "/releases/download/") !== 0) return;
        card.href = url;
        var size = card.querySelector("[data-size]");
        if (size) size.textContent = a.name + " · " + mb(a.size);
      });
    })
    .catch(function () { /* offline or rate-limited: the cards keep linking to the release page */ });
})();
