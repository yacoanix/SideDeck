/* SideDeck panel: authenticated WebSocket, sensor screen and deck pages.
 * Plain JavaScript on purpose (no framework, no build step) and conservative syntax so it runs
 * on old Android WebViews. The panel only ever sends its own token and "press <button id>";
 * everything that runs lives in the PC's local config.
 * The token never touches page storage: the SideDeck Android app keeps it natively (Keystore) and
 * hands it over through the bridge, only while the page is the pinned origin. Pairing happens in
 * a native screen of the app, never in this page. */
(function () {
  "use strict";

  // Older versions kept the token in localStorage; remove any leftover (it is never read or written).
  try {
    localStorage.removeItem("sidedeck.token");
  } catch (err) {
    /* storage is disabled in the app's WebView */
  }
  var CLOSE_POLICY = 1008;
  var BACKOFF_MIN = 1000;
  var BACKOFF_MAX = 30000;

  var C = window.SDCore;
  var SDInd = window.SDInd;

  var lang = (navigator.language || "en").slice(0, 2) === "es" ? "es" : "en";
  var S = C.STRINGS[lang];
  document.documentElement.lang = lang;
  SDInd.setStrings(S);
  SDInd.setAnimation("continuous");
  document.getElementById("pair-title").textContent = S.pairTitle;
  document.getElementById("back").textContent = S.back;

  function $(id) {
    return document.getElementById(id);
  }
  function parseJson(text) {
    try {
      return JSON.parse(text);
    } catch (err) {
      return null;
    }
  }
  function clamp(v, lo, hi) {
    return v < lo ? lo : v > hi ? hi : v;
  }

  var pairForm = $("pair");
  var app = $("app");
  var off = $("off");
  var track = $("track");
  var view = $("view");
  var nav = $("nav");
  var socket = null;
  var backoff = BACKOFF_MIN;
  var retryTimer = 0;
  var wakeLock = null;
  var mode = "off"; // what is shown: "pair", "live", "offline" or "off" (black, PC locked)
  var want = ""; // the same, without the PC lock
  var asleep = false; // the PC reported that it is locked
  var noteKey = "connecting";
  var awake = false; // whether the screen is being kept on
  var idle = false; // disconnected for so long that the screen is no longer kept on
  var idleTimer = 0;

  /* ---- sensor values: resolved, smoothed and drawn on the page that is on screen ------------- */

  // One mutable context for every indicator: values by sensor id, real totals, "jump" flag.
  var ctx = { v: null, max: {}, snap: false };
  var smooth = C.makeSmoother(C.SETTINGS.emaAlpha);
  var graphs = []; // sparklines of the top-level pages keep their history while hidden

  function onSensors(data) {
    var r = C.resolve(data, new Date());
    ctx.v = smooth(r.v);
    ctx.max = r.max;
    for (var g = 0; g < graphs.length; g++) graphs[g].push(ctx);
    for (var f = 0; f < folderInds.length; f++) if (folderInds[f].push) folderInds[f].push(ctx);
    // Redrawing in the middle of a page change drops frames: the latest reading waits.
    if (sliding || touch.state === 2) stale = true;
    else render(false);
  }

  function draw(list) {
    for (var i = 0; i < list.length; i++) list[i].update(ctx);
  }
  // Only the page on screen is drawn (a folder covers the page below it); `snap` makes the
  // numbers jump to their value instead of rolling from a stale one.
  function render(snap) {
    if (!ctx.v || app.hidden || document.hidden) return;
    stale = false;
    ctx.snap = snap;
    draw(folders.length ? folderInds : pageInds[index] || []);
  }

  var stale = false; // a reading arrived during a page change and has not been drawn
  function drawHeld() {
    if (stale && !sliding && touch.state !== 2) render(false);
  }

  // Font sizes of the big numbers are computed from the box they sit in, once per layout.
  var needFit = true;
  function fitAll() {
    if (app.hidden) return;
    needFit = false;
    var lists = pageInds.concat([folderInds]);
    for (var i = 0; i < lists.length; i++) SDInd.fitAll(lists[i]);
  }
  var resizeTimer = 0;
  window.addEventListener("resize", function () {
    clearTimeout(resizeTimer);
    resizeTimer = setTimeout(function () {
      needFit = true;
      fitAll();
    }, 200);
  });

  /* ---- screen wake lock (released so the device can sleep) ------------------------------- */

  function requestWakeLock() {
    if (!navigator.wakeLock || wakeLock || !awake) return;
    navigator.wakeLock
      .request("screen")
      .then(function (lock) {
        if (!awake) {
          lock.release().catch(function () {});
          return;
        }
        wakeLock = lock;
        lock.addEventListener("release", function () {
          wakeLock = null;
        });
      })
      .catch(function () {});
  }
  function releaseWakeLock() {
    if (wakeLock) {
      wakeLock.release().catch(function () {});
      wakeLock = null;
    }
  }
  document.addEventListener("visibilitychange", function () {
    if (document.visibilityState !== "visible") settle(); // no transitionend while hidden
    disarm(); // a button armed before the screen went away must not stay armed
    if (document.visibilityState === "visible") {
      requestWakeLock();
      render(true);
    }
  });

  /* ---- pixel shift (burn-in protection): always on, one device pixel at a time ------------- */

  // A whole cycle takes about 8.5 minutes; no CSS transition, which would cost extra frames.
  var SHIFT_CYCLE_MS = 512000;
  var shiftIndex = 0;
  function shiftStep() {
    var dpr = window.devicePixelRatio || 1;
    var path = C.shiftPath(C.shiftRadius(dpr));
    var at = path[shiftIndex % path.length];
    shiftIndex = (shiftIndex + 1) % path.length;
    document.body.style.transform = "translate(" + at[0] / dpr + "px," + at[1] / dpr + "px)";
    setTimeout(shiftStep, SHIFT_CYCLE_MS / path.length);
  }
  shiftStep();

  /* ---- modes: not-paired notice, no connection, black screen (PC locked), live ---------------- */

  // Without a PC the screen is kept on this long, then the device's own timeout decides: the
  // message must be readable, but a PC that is off all night must not burn it into the panel.
  var IDLE_MS = 600000;

  function bridge(name, value) {
    if (!window.SideDeck || typeof window.SideDeck[name] !== "function") return false;
    try {
      window.SideDeck[name](value);
    } catch (err) {
      /* ignore */
    }
    return true;
  }

  // The Android app's flags; in a plain browser they do not exist. setScreenOn(false) also dims
  // the backlight, so it is kept for the PC lock; setKeepAwake(false) only lets the device sleep
  // (older apps lack it and dim then too).
  function applyScreen() {
    if (mode === "off") bridge("setScreenOn", false);
    else if (awake) bridge("setScreenOn", true);
    else if (!bridge("setKeepAwake", false)) bridge("setScreenOn", false);
  }

  // The level set on the PC, for the Android app; -1 leaves the device's own brightness.
  function setBrightness(percent) {
    bridge(
      "setBrightness",
      typeof percent === "number" && isFinite(percent) ? clamp(Math.round(percent), 10, 100) : -1,
    );
  }

  function stopIdleTimer() {
    clearTimeout(idleTimer);
    idle = false;
  }
  function startIdleTimer() {
    stopIdleTimer();
    idleTimer = setTimeout(function () {
      idle = true;
      refresh();
    }, IDLE_MS);
  }

  // Shows what `want` and the PC lock ask for.
  function refresh() {
    mode = asleep && want !== "pair" ? "off" : want;
    if (mode !== "live") disarm();
    pairForm.hidden = mode !== "pair";
    app.hidden = mode !== "live";
    off.hidden = mode !== "off" && mode !== "offline";
    off.className = mode === "off" ? "black" : "";
    $("note").textContent = mode === "offline" ? S[noteKey] : "";
    awake = mode === "live" || mode === "pair" || (mode === "offline" && !idle);
    applyScreen();
    if (mode === "live" || (mode === "offline" && awake)) {
      requestWakeLock();
      if (mode === "live" && needFit) fitAll();
    } else releaseWakeLock();
  }

  function setMode(next) {
    // Reconnection attempts must not restart the countdown; only losing the connection does.
    if (next !== "offline") stopIdleTimer();
    else if (want !== "offline") startIdleTimer();
    want = next;
    refresh();
  }

  // A tap while there is no connection shows the message, also over the black screen left by a
  // PC that was locked (and then slept or shut down), and keeps the screen on for a while again.
  off.addEventListener("click", function () {
    if (want !== "offline") return;
    asleep = false; // unknown by now; the PC says it again on reconnection
    startIdleTimer();
    refresh();
  });

  // The Android app keeps the token it got while pairing natively and hands it over here; the
  // bridge only answers while the page is the pinned https origin. In a plain browser there is no
  // bridge, so there is no token and the panel stays on the "not paired" message.
  function bridgeToken() {
    if (window.SideDeck && typeof window.SideDeck.getToken === "function") {
      try {
        return String(window.SideDeck.getToken() || "");
      } catch (err) {
        /* ignore */
      }
    }
    return "";
  }
  function tokenRejected() {
    if (window.SideDeck && typeof window.SideDeck.tokenRejected === "function") {
      try {
        window.SideDeck.tokenRejected();
      } catch (err) {
        /* ignore */
      }
    }
  }

  /* ---- navigation: swipe, bottom bar and arrow keys -------------------------------------- */

  var pages = []; // one screen per top-level page, in layout order
  var pageInds = []; // the indicators of each screen, same order
  var navButtons = [];
  var index = 0;
  // Set while the current touch gesture is a swipe, so it never presses the button it started on.
  var swiped = false;

  // A page is sliding into place. `transitionend` ends it; the timer covers the slides that
  // never send one (nothing moved, or the page was not being drawn).
  var SLIDE_MS = 200;
  var sliding = false;
  var slideTimer = 0;

  // Asks the Android app for the display's full frame rate while a page moves; older apps lack it.
  function smoothMotion(on) {
    bridge("setSmoothMotion", on);
  }

  // Forgets the slide in progress without touching the track.
  function endSlide() {
    if (!sliding) return false;
    sliding = false;
    clearTimeout(slideTimer);
    smoothMotion(false);
    return true;
  }

  // The slide is over: drop the layer and draw what arrived meanwhile.
  // (A layout that arrived during it is applied too.)
  function settle() {
    if (!endSlide()) return;
    track.style.willChange = "";
    track.style.transform = "translate(" + -index * 100 + "%,0)";
    drawHeld();
    applyWaiting();
  }

  function go(i, animate) {
    disarm();
    endSlide();
    index = clamp(i, 0, Math.max(0, pages.length - 1));
    // The track is only promoted to its own layer while it moves (see settle above), so the
    // idle sensor page does not keep a large composited layer that is re-rastered every tick.
    if (animate) {
      sliding = true;
      smoothMotion(true);
      slideTimer = setTimeout(settle, SLIDE_MS + 100);
    }
    track.style.transition = animate ? "transform " + SLIDE_MS + "ms ease-out" : "none";
    track.style.willChange = animate ? "transform" : "";
    track.style.transform = animate
      ? "translate3d(" + -index * 100 + "%,0,0)"
      : "translate(" + -index * 100 + "%,0)";
    for (var n = 0; n < navButtons.length; n++) {
      navButtons[n].className = n === index ? "on" : "";
    }
    render(true);
  }

  track.addEventListener("transitionend", function (e) {
    if (e.target === track) settle(); // the needles' transitions bubble up here too
  });

  // A page change asked by the user (as opposed to an automatic one).
  function userGo(i) {
    if (i >= 0 && i < pages.length && i !== index) autoPage.manual();
    go(i, true);
  }

  function addNav(label) {
    var b = document.createElement("button");
    b.type = "button";
    b.textContent = label;
    var n = navButtons.length;
    b.addEventListener("click", function () {
      userGo(n);
    });
    nav.appendChild(b);
    navButtons.push(b);
  }

  var touch = { x: 0, y: 0, t: 0, dx: 0, w: 0, state: 0 }; // state: 0 idle, 1 pending, 2 swipe, 3 ignore

  view.addEventListener(
    "touchstart",
    function (e) {
      if (e.touches.length !== 1) {
        touch.state = 3;
        drawHeld(); // a second finger abandons the drag
        return;
      }
      touch.x = e.touches[0].clientX;
      touch.y = e.touches[0].clientY;
      touch.t = e.timeStamp;
      swiped = false; // a new gesture: its tap counts, however soon after a swipe
      touch.dx = 0;
      touch.w = view.clientWidth;
      touch.state = 1;
    },
    { passive: true },
  );
  view.addEventListener(
    "touchmove",
    function (e) {
      if (touch.state === 0) return;
      var mx = e.touches[0].clientX - touch.x;
      var my = e.touches[0].clientY - touch.y;
      if (touch.state === 1) {
        if (Math.abs(mx) < 8 && Math.abs(my) < 8) return;
        touch.state = Math.abs(mx) > Math.abs(my) ? 2 : 3;
        if (touch.state === 2) {
          swiped = true;
          disarm();
          endSlide(); // this drag takes over a slide still in progress
          track.style.transition = "none";
          track.style.willChange = "transform";
        }
      }
      // Claim every drag: otherwise Chromium treats a quick one as a fling, even with
      // `touch-action: none`, and spends the next tap stopping it (no click is sent).
      if (e.cancelable) e.preventDefault();
      if (touch.state !== 2) return;
      touch.dx = mx;
      var edge = (index === 0 && mx > 0) || (index === pages.length - 1 && mx < 0);
      track.style.transform =
        "translate3d(" + (-index * touch.w + (edge ? mx / 3 : mx)) + "px,0,0)";
    },
    { passive: false },
  );
  function touchEnd(e) {
    if (touch.state === 2) {
      var dx = touch.dx;
      var v = dx / Math.max(1, e.timeStamp - touch.t);
      var next = index;
      if (dx < -touch.w * 0.2 || (dx < -30 && v < -0.4)) next++;
      else if (dx > touch.w * 0.2 || (dx > 30 && v > 0.4)) next--;
      userGo(next);
    }
    touch.state = 0;
    drawHeld();
  }
  view.addEventListener("touchend", touchEnd, { passive: true });
  view.addEventListener("touchcancel", touchEnd, { passive: true });
  document.addEventListener("keydown", function (e) {
    if (mode !== "live") return;
    if (e.key === "ArrowRight") userGo(index + 1);
    else if (e.key === "ArrowLeft") userGo(index - 1);
  });

  /* ---- deck pages ------------------------------------------------------------------------- */

  var COLOR_RE = /^#(?:[0-9a-fA-F]{3}|[0-9a-fA-F]{6})$/;
  var keyEls = {};
  var flashTimers = {};
  var layoutSig = "";
  var micEls = [];
  var micMuted = false;
  var theme = "dark"; // the look of dials and rings, fixed while a layout is built
  var folders = []; // open folder pages, innermost last
  var topPages = [];
  var topDom = Object.create(null); // top-level page id -> index in `pages`
  var folderInds = []; // the indicators of the open folder

  function setMic(muted) {
    micMuted = muted;
    for (var i = 0; i < micEls.length; i++) {
      if (muted) micEls[i].classList.add("muted");
      else micEls[i].classList.remove("muted");
    }
  }

  function press(id) {
    if (socket && socket.readyState === 1) {
      socket.send(JSON.stringify({ type: "press", id: id }));
      if (navigator.vibrate) navigator.vibrate(15);
    }
  }

  /* Buttons that need confirmation: the first tap arms them, a second one within CONFIRM_MS
   * sends the press. Only one is armed at a time. A second tap sooner than CONFIRM_MIN_MS is an
   * accidental double tap and is ignored. */
  var CONFIRM_MS = 3000;
  var CONFIRM_MIN_MS = 500;
  var armed = null; // { el, label, text, at, timer }

  function disarm() {
    if (!armed) return;
    clearTimeout(armed.timer);
    armed.el.classList.remove("armed");
    armed.label.textContent = armed.text;
    armed = null;
  }

  // `at` is the timestamp of the arming tap (event time, not the wall clock).
  function arm(el, label, at) {
    disarm();
    armed = {
      el: el,
      label: label,
      text: label.textContent,
      at: at,
      theme: theme,
      timer: setTimeout(disarm, CONFIRM_MS),
    };
    label.textContent = S.confirm;
    el.classList.add("armed");
    if (navigator.vibrate) navigator.vibrate(15);
  }

  /* Pictures of the buttons, sent by the PC once per connection: id -> data: URI. */
  var images = Object.create(null);

  function addImage(el, uri) {
    if (el.querySelector(".pic")) return;
    var img = document.createElement("img");
    img.className = "pic";
    img.alt = "";
    img.src = uri;
    el.insertBefore(img, el.firstChild);
    el.classList.add("has-pic"); // hides the text icon
  }

  function onImage(msg) {
    var uri = C.imageUri(msg.data);
    if (!uri || !C.isImageId(msg.id)) return;
    images[msg.id] = uri;
    // The id is plain hex, safe inside a selector.
    var keys = document.querySelectorAll('.key[data-img="' + msg.id + '"]');
    for (var i = 0; i < keys.length; i++) addImage(keys[i], uri);
  }

  // Forgets the pictures the layout no longer uses (the PC forgets them too and resends).
  function pruneImages(list) {
    var used = Object.create(null);
    (function walk(items) {
      for (var i = 0; i < items.length; i++) {
        var buttons = Array.isArray(items[i].buttons) ? items[i].buttons : [];
        for (var k = 0; k < buttons.length; k++) {
          if (C.isImageId(buttons[k].image)) used[buttons[k].image] = true;
          var a = buttons[k].action;
          if (a && a.kind === "folder" && Array.isArray(a.pages)) walk(a.pages);
        }
      }
    })(list);
    for (var id in images) if (!used[id]) delete images[id];
  }

  function buildKey(b) {
    var el = document.createElement("button");
    el.type = "button";
    el.className = "key";
    if (b.icon) {
      var ic = document.createElement("span");
      ic.className = "ic";
      ic.textContent = b.icon;
      el.appendChild(ic);
    }
    var lb = document.createElement("span");
    lb.className = "lb";
    lb.textContent = b.label;
    el.appendChild(lb);
    el.lb = lb;
    el.button = b;
    if (C.isImageId(b.image)) {
      el.setAttribute("data-img", b.image);
      if (images[b.image]) addImage(el, images[b.image]);
    }
    if (typeof b.color === "string" && COLOR_RE.test(b.color)) {
      el.style.setProperty("--k", b.color);
    }
    var act = b.action && typeof b.action === "object" ? b.action : null;
    el.addEventListener("click", function (e) {
      if (swiped || shielded) return;
      var confirmed = armed !== null && armed.el === el;
      // Too soon to be deliberate: stay armed, and the window still counts from the first tap.
      if (confirmed && e.timeStamp - armed.at < CONFIRM_MIN_MS) return;
      disarm(); // any tap ends a pending confirmation
      if (act && act.kind === "folder" && Array.isArray(act.pages) && act.pages.length) {
        openFolder(act.pages[0]);
      } else if (act && act.kind === "openPage") {
        openPage(String(act.pageId));
      } else if (b.confirm === true && !confirmed) {
        arm(el, lb, e.timeStamp);
      } else {
        press(b.id);
      }
    });
    if (act && act.kind === "micMute") {
      micEls.push(el);
      if (micMuted) el.classList.add("muted");
    }
    keyEls[b.id] = el;
    return el;
  }

  /* Buttons and indicators share the grid. Placed ones (x, y, w, h) take their cells; buttons
   * without a placement take the next cell by index, as the PC's validator assumes. Returns the
   * indicators that were built. */
  function buildGrid(page, grid) {
    var columns = clamp(page.columns | 0, 1, 12);
    grid.style.display = "grid";
    grid.style.gridTemplateColumns = "repeat(" + columns + ",minmax(0,1fr))";
    grid.style.gridTemplateRows = "repeat(" + clamp(page.rows | 0, 1, 12) + ",minmax(0,1fr))";
    var made = [];
    var buttons = Array.isArray(page.buttons) ? page.buttons : [];
    for (var k = 0; k < buttons.length; k++) {
      var key = buildKey(buttons[k]);
      var area = C.cssArea(C.place(buttons[k], k, columns));
      key.style.gridColumn = area.column;
      key.style.gridRow = area.row;
      grid.appendChild(key);
    }
    var items = Array.isArray(page.indicators) ? page.indicators : [];
    for (var n = 0; n < items.length; n++) {
      var item = items[n];
      if (!item || typeof item !== "object") continue;
      try {
        var ind = SDInd.build(item, theme);
        var cells = C.cssArea(C.place(item, n, columns));
        ind.node.style.gridColumn = cells.column;
        ind.node.style.gridRow = cells.row;
        grid.appendChild(ind.node);
        made.push(ind);
      } catch (err) {
        /* one broken indicator must not take the page down */
      }
    }
    return made;
  }

  /* Folders are built on demand and thrown away on close, so they cost nothing while closed. */
  function showFolder() {
    disarm();
    var box = $("folder");
    var grid = $("fgrid");
    // Forget the keys of the page being replaced.
    var gone = grid.querySelectorAll(".key");
    for (var i = 0; i < gone.length; i++) {
      var at = micEls.indexOf(gone[i]);
      if (at >= 0) micEls.splice(at, 1);
    }
    // ...and the ack targets that point at them.
    for (var id in keyEls) {
      if (Object.prototype.hasOwnProperty.call(keyEls, id) && grid.contains(keyEls[id])) {
        delete keyEls[id];
      }
    }
    grid.textContent = "";
    folderInds = [];
    if (!folders.length) {
      box.hidden = true;
      render(true);
      return;
    }
    var page = folders[folders.length - 1];
    $("ftitle").textContent = String(page.name || page.id);
    folderInds = buildGrid(page, grid);
    // A sparkline needs a first point right away (top-level ones collect while hidden).
    if (ctx.v)
      for (var g = 0; g < folderInds.length; g++) if (folderInds[g].push) folderInds[g].push(ctx);
    box.hidden = false;
    needFit = true;
    fitAll();
    render(true);
  }
  function openFolder(page) {
    autoPage.manual();
    folders.push(page);
    showFolder();
  }
  $("back").addEventListener("click", function () {
    autoPage.manual();
    folders.pop();
    showFolder();
  });

  function openPage(id) {
    autoPage.manual();
    var top = id in topDom ? topDom[id] : -1;
    folders = [];
    if (top >= 0) {
      showFolder();
      go(top, true);
      return;
    }
    var page = C.findPage(topPages, id);
    if (page) folders = [page];
    showFolder();
  }

  /* ---- automatic page switching: the PC names a page, the user's own choice wins ------------ */

  // A finger on the screen holds automatic changes back; the delay after lifting it lets the
  // tap's click reach the button it was aimed at first.
  var TOUCH_SETTLE_MS = 350;
  var touching = false;
  var settleTimer = 0;

  // Set for a moment after an automatic move interrupted a confirmation: the second tap may
  // already be on its way, and it must not press whatever is under the finger now.
  var SHIELD_MS = 1000;
  var shielded = false;
  var shieldTimer = 0;

  function shield() {
    shielded = true;
    clearTimeout(shieldTimer);
    shieldTimer = setTimeout(function () {
      shielded = false;
    }, SHIELD_MS);
  }

  function moveTo(i, stack) {
    var redraw = folders.length || stack.length;
    if (armed && (redraw || i !== index)) shield();
    folders = stack.slice();
    if (redraw) showFolder();
    go(i, mode === "live" && i !== index);
  }

  var autoPage = C.makeAutoPage({
    busy: function () {
      return touching;
    },
    has: function (id) {
      return id in topDom;
    },
    place: function () {
      var page = topPages[index];
      return { id: page ? page.id : "", folders: folders.slice() };
    },
    show: function (id) {
      moveTo(topDom[id], []);
    },
    restore: function (back) {
      if (back.id in topDom) moveTo(topDom[back.id], back.folders);
    },
  });

  document.addEventListener(
    "touchstart",
    function () {
      clearTimeout(settleTimer);
      touching = true;
    },
    { passive: true },
  );
  function lifted(e) {
    if (e.touches && e.touches.length) return;
    clearTimeout(settleTimer);
    settleTimer = setTimeout(function () {
      touching = false;
      applyWaiting();
      autoPage.apply();
    }, TOUCH_SETTLE_MS);
  }
  document.addEventListener("touchend", lifted, { passive: true });
  document.addEventListener("touchcancel", lifted, { passive: true });

  // Files of the PC build this page was loaded from. A different build in a later layout means
  // the PC app was updated while this page stayed open: reload to get the new files.
  var loadedBuild = "";

  /* The PC sends a new layout after every edit. It waits for a finger on the screen or a page in
   * motion: replacing what is under them would break the gesture. Only the latest one is kept. */
  var waiting = null;

  function applyLayout(layout, raw) {
    if (typeof layout.build === "string" && layout.build) {
      if (loadedBuild && loadedBuild !== layout.build) {
        location.reload();
        return;
      }
      loadedBuild = layout.build;
    }
    waiting = { layout: layout, raw: raw };
    applyWaiting();
  }

  function applyWaiting() {
    if (!waiting || (pages.length && (touching || sliding))) return;
    var next = waiting;
    waiting = null;
    showLayout(next.layout, next.raw);
  }

  // Sparkline histories of the widgets that are built, by indicator and sensor.
  function histories() {
    var kept = Object.create(null);
    var lists = pageInds.concat([folderInds]);
    for (var i = 0; i < lists.length; i++) {
      for (var k = 0; k < lists[i].length; k++) {
        var ind = lists[i][k];
        if (ind.samples && ind.samples.length) kept[ind.key] = ind.samples;
      }
    }
    return kept;
  }
  // Gives the new widgets the history of the ones they replace; the rest is dropped.
  function restore(list, kept) {
    for (var i = 0; i < list.length; i++) {
      var samples = list[i].samples;
      var old = samples && kept[list[i].key];
      if (!old) continue;
      samples.length = 0;
      Array.prototype.push.apply(samples, old);
    }
  }

  // The page and folders on screen, to tell whether a button is still where it was.
  function whereAmI() {
    return [topPages[index] ? topPages[index].id : ""]
      .concat(
        folders.map(function (f) {
          return f.id;
        }),
      )
      .join("/");
  }

  // Takes the pending confirmation aside, so that rebuilding does not end it.
  function holdArmed() {
    if (!armed) return null;
    var held = armed;
    armed = null;
    held.where = whereAmI();
    held.button = JSON.stringify(held.el.button);
    return held;
  }
  // It goes on only on the very same button, unchanged, in the same place and look. Otherwise
  // the second tap may be on its way: it must not press whatever is under the finger now.
  function resumeArmed(held) {
    if (!held) return;
    var el = keyEls[held.el.button.id];
    held.el.classList.remove("armed");
    held.label.textContent = held.text;
    var same = el && held.theme === theme && whereAmI() === held.where;
    if (same && JSON.stringify(el.button) === held.button) {
      held.el = el;
      held.label = el.lb;
      held.text = el.lb.textContent;
      held.label.textContent = S.confirm;
      el.classList.add("armed");
      armed = held;
      return;
    }
    clearTimeout(held.timer);
    shield();
  }

  function showLayout(layout, raw) {
    SDInd.setAnimation(layout.animation);
    theme = window.SDFaces.themeName(layout.theme);
    document.documentElement.setAttribute("data-theme", theme);
    var sig = theme + raw; // another theme draws other faces: rebuild
    if (sig === layoutSig) return;
    layoutSig = sig;
    var list = Array.isArray(layout.pages) ? layout.pages : [];
    // The PC sends a new layout on every edit: stay on the same page and folder.
    var place = C.samePlace(
      list,
      topPages[index] ? topPages[index].id : "",
      folders.map(function (f) {
        return f.id;
      }),
      index,
    );
    var held = holdArmed();
    var kept = histories();
    topPages = list;
    pruneImages(list);
    topDom = Object.create(null);
    folders = [];
    micEls = [];
    pageInds = [];
    graphs = [];
    SDInd.counters.clear();
    while (pages.length) track.removeChild(pages.pop());
    while (navButtons.length) nav.removeChild(navButtons.pop());
    keyEls = {};
    showFolder();
    for (var p = 0; p < list.length; p++) {
      var page = list[p];
      topDom[page.id] = pages.length;
      var grid = document.createElement("section");
      grid.className = "page deck";
      var made = buildGrid(page, grid);
      restore(made, kept);
      for (var m = 0; m < made.length; m++) if (made[m].push) graphs.push(made[m]);
      track.appendChild(grid);
      pages.push(grid);
      pageInds.push(made);
      addNav(String(page.name || page.id));
    }
    needFit = true;
    fitAll();
    folders = place.folders;
    if (folders.length) {
      showFolder();
      restore(folderInds, kept);
    }
    go(place.index, false);
    resumeArmed(held);
    autoPage.layout();
  }

  function ack(msg) {
    var el = keyEls[msg.id];
    if (!el) return;
    el.classList.remove("ok", "err");
    el.classList.add(msg.ok ? "ok" : "err");
    clearTimeout(flashTimers[msg.id]);
    flashTimers[msg.id] = setTimeout(function () {
      el.classList.remove("ok", "err");
    }, 300);
  }

  /* ---- connection ---------------------------------------------------------------------------- */

  function showPairing() {
    setMode("pair");
  }

  function scheduleReconnect() {
    clearTimeout(retryTimer);
    var delay = backoff + Math.floor(Math.random() * 500);
    backoff = Math.min(backoff * 2, BACKOFF_MAX);
    retryTimer = setTimeout(connect, delay);
  }

  // `quiet` keeps what is on screen while the connection comes back.
  function connect(quiet) {
    var token = bridgeToken();
    if (!token) {
      showPairing();
      return;
    }
    if (quiet !== true) setMode("offline");
    var scheme = location.protocol === "https:" ? "wss://" : "ws://";
    var ws = new WebSocket(scheme + location.host + "/ws");
    socket = ws;
    ws.onopen = function () {
      ws.send(JSON.stringify({ type: "hello", token: token }));
    };
    ws.onmessage = function (event) {
      var msg = parseJson(event.data);
      if (!msg) return;
      if (msg.type === "layout") {
        setBrightness(msg.brightness);
        applyLayout(msg, JSON.stringify(msg.pages));
        if (want !== "live") {
          setMode("live");
          backoff = BACKOFF_MIN;
          go(index, false);
        }
      } else if (msg.type === "autoPage") {
        autoPage.set(typeof msg.id === "string" ? msg.id : null);
      } else if (msg.type === "image") {
        onImage(msg);
      } else if (msg.type === "sensors") {
        onSensors(msg.data);
      } else if (msg.type === "ack") {
        ack(msg);
      } else if (msg.type === "power") {
        asleep = msg.screen === "off";
        bridge("setPcLocked", asleep);
        refresh();
      } else if (msg.type === "state") {
        setMic(msg.micMuted === true);
      }
    };
    ws.onclose = function (event) {
      if (socket !== ws) return;
      socket = null;
      if (event.code === CLOSE_POLICY) {
        // Revoked: the app forgets the token and shows its own pairing screen.
        tokenRejected();
        showPairing();
        return;
      }
      noteKey = "reconnecting";
      setMode("offline");
      scheduleReconnect();
    };
  }

  // For the Android app: with the tablet's screen off it listens for the PC itself, so the
  // page drops its connection (keeping what it shows) until the app is back.
  var suspended = false;
  window.SideDeckPanel = {
    setPowerSaving: SDInd.setPowerSaving,
    suspend: function () {
      if (suspended) return;
      suspended = true;
      clearTimeout(retryTimer);
      var ws = socket;
      socket = null; // its close is expected: no reconnection
      if (ws) ws.close();
    },
    resume: function () {
      if (!suspended) return;
      suspended = false;
      if (want !== "pair") connect(true);
    },
  };

  go(0, false);
  connect();
})();
