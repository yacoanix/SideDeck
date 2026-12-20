/* SideDeck panel: pairing, authenticated WebSocket, sensor screen and deck pages.
 * Plain JavaScript on purpose (no framework, no build step) and conservative syntax so it runs
 * on old Android WebViews. The panel only ever sends its own token and "press <button id>";
 * everything that runs lives in the PC's local config. */
(function () {
  "use strict";

  var TOKEN_KEY = "sidedeck.token";
  var CLOSE_POLICY = 1008;
  var BACKOFF_MIN = 1000;
  var BACKOFF_MAX = 30000;
  var MAX_CORES = 64;
  var ND = "\u2014";

  var STRINGS = {
    en: {
      connecting: "Connecting...",
      reconnecting: "Disconnected. Retrying...",
      pairTitle: "Enter the pairing code shown on the PC",
      code: "Pairing code",
      deviceName: "Device name",
      pair: "Pair",
      invalid: "Wrong or expired code.",
      locked: "Too many attempts. Try again in {n} s.",
      failed: "Could not reach the PC.",
      sensors: "Sensors",
      gpu: "GPU",
      cpu: "CPU",
      ram: "RAM",
      fps: "FPS",
      temp: "Temperature",
      load: "Load",
      coreClock: "Core clock",
      memClock: "Memory clock",
      clock: "Clock",
      power: "Power",
      fan: "Fan",
      vram: "VRAM",
      cores: "Cores",
      limPower: "PWR",
      limTemp: "TEMP",
      limVolt: "VOLT",
      limIdle: "IDLE",
      back: "\u2039 Back",
    },
    es: {
      connecting: "Conectando...",
      reconnecting: "Desconectado. Reintentando...",
      pairTitle: "Introduce el c\u00f3digo de emparejamiento que muestra el PC",
      code: "C\u00f3digo de emparejamiento",
      deviceName: "Nombre del dispositivo",
      pair: "Emparejar",
      invalid: "C\u00f3digo incorrecto o caducado.",
      locked: "Demasiados intentos. Reint\u00e9ntalo en {n} s.",
      failed: "No se pudo contactar con el PC.",
      sensors: "Sensores",
      gpu: "GPU",
      cpu: "CPU",
      ram: "RAM",
      fps: "FPS",
      temp: "Temperatura",
      load: "Carga",
      coreClock: "Reloj del n\u00facleo",
      memClock: "Reloj de memoria",
      clock: "Reloj",
      power: "Consumo",
      fan: "Ventilador",
      vram: "VRAM",
      cores: "N\u00facleos",
      limPower: "PWR",
      limTemp: "TEMP",
      limVolt: "VOLT",
      limIdle: "REPOSO",
      back: "\u2039 Atr\u00e1s",
    },
  };
  var lang = (navigator.language || "en").slice(0, 2) === "es" ? "es" : "en";
  var S = STRINGS[lang];
  document.documentElement.lang = lang;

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
  var mode = "off";
  var want = "off"; // requested mode; the screen stays black while asleep (PC locked)
  var asleep = false;
  var noteKey = "connecting";
  var noteTimer = 0;

  /* ---- cached setters: the DOM is only touched when a value really changed ------------- */

  function text(el) {
    var last = null;
    return function (s) {
      if (s !== last) {
        last = s;
        el.textContent = s;
      }
    };
  }
  function bar(el, axis) {
    var last = -1;
    return function (pct) {
      var v = pct === null || pct === undefined ? 0 : clamp(Math.round(pct), 0, 100);
      if (v !== last) {
        last = v;
        el.style.transform = axis + "(" + v / 100 + ")";
      }
    };
  }
  function flag(el, cls) {
    var last = false;
    return function (on) {
      if (on !== last) {
        last = on;
        if (on) el.classList.add(cls);
        else el.classList.remove(cls);
      }
    };
  }

  function num(v, digits, unit) {
    if (v === null || v === undefined) return ND;
    return v.toFixed(digits) + (unit ? " " + unit : "");
  }
  function gb(mb, digits) {
    return (mb / 1024).toFixed(digits);
  }
  function pct(used, total) {
    return used === null || used === undefined || !total ? null : (used / total) * 100;
  }

  /* ---- static strings and the setters of the sensor screen ------------------------------ */

  var K = {};
  var B = {};
  var coreBars = [];
  var hot = {};

  (function bind() {
    var i, els;
    els = document.querySelectorAll("[data-s]");
    for (i = 0; i < els.length; i++) els[i].textContent = S[els[i].getAttribute("data-s")];
    els = document.querySelectorAll("[data-k]");
    for (i = 0; i < els.length; i++) K[els[i].getAttribute("data-k")] = text(els[i]);
    els = document.querySelectorAll("[data-b]");
    for (i = 0; i < els.length; i++) B[els[i].getAttribute("data-b")] = bar(els[i], "scaleX");
    hot.gpu = flag(document.querySelector('[data-k="gpuTemp"]'), "hot");
    hot.cpu = flag(document.querySelector('[data-k="cpuTemp"]'), "hot");
    hot.gpuLim = flag($("gpu").querySelector(".lim"), "idle");
    $("pair-title").textContent = S.pairTitle;
    $("code-label").textContent = S.code;
    $("name-label").textContent = S.deviceName;
    $("pair-button").textContent = S.pair;
    $("back").textContent = S.back;
  })();

  function setCores(cores) {
    var n = Math.min(cores.length, MAX_CORES);
    var holder = $("cores");
    if (coreBars.length !== n) {
      holder.textContent = "";
      coreBars = [];
      for (var i = 0; i < n; i++) {
        var cell = document.createElement("div");
        cell.className = "core";
        var fill = document.createElement("i");
        cell.appendChild(fill);
        holder.appendChild(cell);
        coreBars.push(bar(fill, "scaleY"));
      }
    }
    for (var j = 0; j < n; j++) coreBars[j](cores[j].load);
  }

  var latest = null;

  function renderSensors(d) {
    var g = d.gpu;
    var c = d.cpu;
    var r = d.ram;
    var f = d.fps;
    var l = g.limits;
    K.gpuName(g.name || ND);
    K.gpuTemp(num(g.temp, 0, "\u00b0C"));
    hot.gpu(g.temp !== null && g.temp >= 80);
    K.gpuLoad(num(g.load, 0, "%"));
    K.gpuCore(num(g.coreClock, 0, "MHz"));
    K.gpuMem(num(g.memClock, 0, "MHz"));
    K.gpuPower(num(g.power, 0, "W"));
    var fan = [];
    if (g.fanPct !== null) fan.push(Math.round(g.fanPct) + "%");
    if (g.fanRpm !== null) fan.push(Math.round(g.fanRpm) + " rpm");
    K.gpuFan(fan.length ? fan.join(" \u00b7 ") : ND);
    K.gpuVram(
      g.vramUsed === null
        ? ND
        : gb(g.vramUsed, 1) + (g.vramTotal ? " / " + gb(g.vramTotal, 1) : "") + " GB",
    );
    B.gpuVram(pct(g.vramUsed, g.vramTotal));
    var lim = [];
    if (l.power) lim.push(S.limPower);
    if (l.temp) lim.push(S.limTemp);
    if (l.voltage) lim.push(S.limVolt);
    var idleOnly = lim.length === 0 && l.noLoad === true;
    if (idleOnly) lim.push(S.limIdle);
    K.gpuLim(lim.join(" \u00b7 "));
    hot.gpuLim(idleOnly);

    K.cpuName(c.name || ND);
    K.cpuTemp(num(c.temp, 0, "\u00b0C"));
    hot.cpu(c.temp !== null && c.temp >= 85);
    K.cpuLoad(num(c.load, 0, "%"));
    K.cpuClock(num(c.clock, 0, "MHz"));
    K.cpuPower(num(c.power, 0, "W"));
    setCores(c.cores);

    K.ramText(r.usedMb === null ? ND : gb(r.usedMb, 1) + " / " + gb(r.totalMb, 1) + " GB");
    B.ram(pct(r.usedMb, r.totalMb));

    K.fpsValue(f.value === null ? ND : String(Math.round(f.value)));
    K.fpsApp(f.app || "");
  }

  /* ---- screen wake lock (released when disconnected so the device can sleep) ------------ */

  function requestWakeLock() {
    if (!navigator.wakeLock || wakeLock || mode !== "live") return;
    navigator.wakeLock
      .request("screen")
      .then(function (lock) {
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
    if (document.visibilityState === "visible") {
      requestWakeLock();
      if (index === 0 && latest) renderSensors(latest);
    }
  });

  /* ---- pixel shift (burn-in protection): a few pixels every minute ---------------------- */

  var SHIFTS = [
    [0, 0],
    [3, 0],
    [3, 3],
    [0, 3],
    [-3, 3],
    [-3, 0],
    [-3, -3],
    [0, -3],
    [3, -3],
  ];
  var shiftIndex = 0;
  setInterval(function () {
    shiftIndex = (shiftIndex + 1) % SHIFTS.length;
    document.body.style.transform =
      "translate(" + SHIFTS[shiftIndex][0] + "px," + SHIFTS[shiftIndex][1] + "px)";
  }, 60000);

  /* ---- modes: pairing form, black screen (disconnected), live ---------------------------- */

  function flashNote() {
    if (asleep) return;
    $("note").textContent = S[noteKey];
    clearTimeout(noteTimer);
    noteTimer = setTimeout(function () {
      $("note").textContent = "";
    }, 4000);
  }

  // The Android app exposes SideDeck.setScreenOn(bool); in a plain browser it does not exist.
  function setScreenOn(on) {
    if (window.SideDeck && typeof window.SideDeck.setScreenOn === "function") {
      try {
        window.SideDeck.setScreenOn(on);
      } catch (err) {
        /* ignore */
      }
    }
  }

  // In Wi-Fi mode the Android app keeps the token it got while pairing natively and hands it over
  // here; the bridge only answers on the pinned https origin (and returns "" over USB).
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

  function setMode(next) {
    want = next;
    mode = next === "live" && asleep ? "off" : next;
    next = mode;
    pairForm.hidden = next !== "pair";
    app.hidden = next !== "live";
    off.hidden = next !== "off";
    setScreenOn(next !== "off"); // let the device sleep while black (PC locked or disconnected)
    if (next === "live") requestWakeLock();
    else releaseWakeLock();
  }

  // The screen stays black while there is no connection; a tap shows the reason briefly.
  off.addEventListener("click", flashNote);

  /* ---- navigation: swipe, bottom bar and arrow keys -------------------------------------- */

  var pages = [$("sensors")];
  var navButtons = [];
  var index = 0;
  var lastDrag = 0;

  function go(i, animate) {
    index = clamp(i, 0, pages.length - 1);
    // The track is only promoted to its own layer while it moves (see settle below), so the
    // idle sensor page does not keep a large composited layer that is re-rastered every tick.
    track.style.transition = animate ? "transform 200ms ease-out" : "none";
    track.style.willChange = animate ? "transform" : "";
    track.style.transform = animate
      ? "translate3d(" + -index * 100 + "%,0,0)"
      : "translate(" + -index * 100 + "%,0)";
    for (var n = 0; n < navButtons.length; n++) {
      navButtons[n].className = n === index ? "on" : "";
    }
    if (index === 0 && latest) renderSensors(latest);
  }

  track.addEventListener("transitionend", function () {
    track.style.willChange = "";
    track.style.transform = "translate(" + -index * 100 + "%,0)";
  });

  function addNav(label) {
    var b = document.createElement("button");
    b.type = "button";
    b.textContent = label;
    var n = navButtons.length;
    b.addEventListener("click", function () {
      go(n, true);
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
        return;
      }
      touch.x = e.touches[0].clientX;
      touch.y = e.touches[0].clientY;
      touch.t = e.timeStamp;
      touch.dx = 0;
      touch.w = view.clientWidth;
      touch.state = 1;
    },
    { passive: true },
  );
  view.addEventListener(
    "touchmove",
    function (e) {
      if (touch.state === 0 || touch.state === 3) return;
      var mx = e.touches[0].clientX - touch.x;
      var my = e.touches[0].clientY - touch.y;
      if (touch.state === 1) {
        if (Math.abs(mx) < 8 && Math.abs(my) < 8) return;
        touch.state = Math.abs(mx) > Math.abs(my) ? 2 : 3;
        if (touch.state === 3) return;
        track.style.transition = "none";
        track.style.willChange = "transform";
      }
      touch.dx = mx;
      var edge = (index === 0 && mx > 0) || (index === pages.length - 1 && mx < 0);
      track.style.transform =
        "translate3d(" + (-index * touch.w + (edge ? mx / 3 : mx)) + "px,0,0)";
    },
    { passive: true },
  );
  function touchEnd(e) {
    if (touch.state === 2) {
      var dx = touch.dx;
      var v = dx / Math.max(1, e.timeStamp - touch.t);
      var next = index;
      if (dx < -touch.w * 0.2 || (dx < -30 && v < -0.4)) next++;
      else if (dx > touch.w * 0.2 || (dx > 30 && v > 0.4)) next--;
      lastDrag = Date.now();
      go(next, true);
    }
    touch.state = 0;
  }
  view.addEventListener("touchend", touchEnd, { passive: true });
  view.addEventListener("touchcancel", touchEnd, { passive: true });
  document.addEventListener("keydown", function (e) {
    if (mode !== "live") return;
    if (e.key === "ArrowRight") go(index + 1, true);
    else if (e.key === "ArrowLeft") go(index - 1, true);
  });

  /* ---- deck pages ------------------------------------------------------------------------- */

  var COLOR_RE = /^#(?:[0-9a-fA-F]{3}|[0-9a-fA-F]{6})$/;
  var keyEls = {};
  var flashTimers = {};
  var layoutSig = "";
  var micEls = [];
  var micMuted = false;
  var folders = []; // open folder pages, innermost last
  var topPages = [];

  function setMic(muted) {
    micMuted = muted;
    for (var i = 0; i < micEls.length; i++) {
      if (muted) micEls[i].classList.add("muted");
      else micEls[i].classList.remove("muted");
    }
  }

  function press(id) {
    if (Date.now() - lastDrag < 300) return;
    if (socket && socket.readyState === 1) {
      socket.send(JSON.stringify({ type: "press", id: id }));
      if (navigator.vibrate) navigator.vibrate(15);
    }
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
    if (typeof b.color === "string" && COLOR_RE.test(b.color)) {
      el.style.setProperty("--k", b.color);
    }
    var act = b.action && typeof b.action === "object" ? b.action : null;
    el.addEventListener("click", function () {
      if (Date.now() - lastDrag < 300) return;
      if (act && act.kind === "folder" && Array.isArray(act.pages) && act.pages.length) {
        openFolder(act.pages[0]);
      } else if (act && act.kind === "openPage") {
        openPage(String(act.pageId));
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

  function buildGrid(page, grid) {
    grid.style.display = "grid";
    grid.style.gridTemplateColumns = "repeat(" + clamp(page.columns | 0, 1, 12) + ",1fr)";
    grid.style.gridTemplateRows = "repeat(" + clamp(page.rows | 0, 1, 12) + ",1fr)";
    var buttons = Array.isArray(page.buttons) ? page.buttons : [];
    for (var k = 0; k < buttons.length; k++) grid.appendChild(buildKey(buttons[k]));
  }

  /* Folders are built on demand and thrown away on close, so they cost nothing while closed. */
  function showFolder() {
    var box = $("folder");
    var grid = $("fgrid");
    // Forget the keys of the page being replaced.
    var gone = grid.querySelectorAll(".key");
    for (var i = 0; i < gone.length; i++) {
      var at = micEls.indexOf(gone[i]);
      if (at >= 0) micEls.splice(at, 1);
    }
    grid.textContent = "";
    if (!folders.length) {
      box.hidden = true;
      return;
    }
    var page = folders[folders.length - 1];
    $("ftitle").textContent = String(page.name || page.id);
    buildGrid(page, grid);
    box.hidden = false;
  }
  function openFolder(page) {
    folders.push(page);
    showFolder();
  }
  $("back").addEventListener("click", function () {
    folders.pop();
    showFolder();
  });

  function findPage(list, id) {
    for (var i = 0; i < list.length; i++) {
      if (list[i].id === id) return list[i];
      var buttons = Array.isArray(list[i].buttons) ? list[i].buttons : [];
      for (var k = 0; k < buttons.length; k++) {
        var a = buttons[k].action;
        if (a && a.kind === "folder" && Array.isArray(a.pages)) {
          var hit = findPage(a.pages, id);
          if (hit) return hit;
        }
      }
    }
    return null;
  }

  function openPage(id) {
    var top = -1;
    for (var i = 0; i < topPages.length; i++) if (topPages[i].id === id) top = i;
    folders = [];
    if (top >= 0) {
      showFolder();
      go(top + 1, true);
      return;
    }
    var page = findPage(topPages, id);
    if (page) folders = [page];
    showFolder();
  }

  function applyLayout(layout, raw) {
    document.documentElement.setAttribute(
      "data-theme",
      layout.theme === "terminal" ? "terminal" : "dark",
    );
    if (raw === layoutSig) return;
    layoutSig = raw;
    var list = Array.isArray(layout.pages) ? layout.pages : [];
    topPages = list;
    folders = [];
    micEls = [];
    showFolder();
    while (pages.length > 1) track.removeChild(pages.pop());
    while (navButtons.length) nav.removeChild(navButtons.pop());
    keyEls = {};
    addNav(S.sensors);
    for (var p = 0; p < list.length; p++) {
      var page = list[p];
      var grid = document.createElement("section");
      grid.className = "page deck";
      buildGrid(page, grid);
      track.appendChild(grid);
      pages.push(grid);
      addNav(String(page.name || page.id));
    }
    go(index, false);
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

  function showPairing(errorText) {
    setMode("pair");
    $("pair-error").textContent = errorText || "";
  }

  function scheduleReconnect() {
    noteKey = "reconnecting";
    clearTimeout(retryTimer);
    var delay = backoff + Math.floor(Math.random() * 500);
    backoff = Math.min(backoff * 2, BACKOFF_MAX);
    retryTimer = setTimeout(connect, delay);
  }

  function connect() {
    var token = localStorage.getItem(TOKEN_KEY) || bridgeToken();
    if (!token) {
      showPairing("");
      return;
    }
    setMode("off");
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
        applyLayout(msg, JSON.stringify(msg.pages));
        if (want !== "live") {
          setMode("live");
          backoff = BACKOFF_MIN;
          go(index, false);
        }
      } else if (msg.type === "sensors") {
        latest = msg.data;
        if (index === 0 && !document.hidden) renderSensors(latest);
      } else if (msg.type === "ack") {
        ack(msg);
      } else if (msg.type === "power") {
        asleep = msg.screen === "off";
        $("note").textContent = "";
        setMode(want);
      } else if (msg.type === "state") {
        setMic(msg.micMuted === true);
      }
    };
    ws.onclose = function (event) {
      if (socket !== ws) return;
      socket = null;
      if (event.code === CLOSE_POLICY) {
        localStorage.removeItem(TOKEN_KEY);
        tokenRejected();
        showPairing("");
        return;
      }
      setMode("off");
      scheduleReconnect();
    };
  }

  /* ---- pairing ------------------------------------------------------------------------------- */

  pairForm.addEventListener("submit", function (event) {
    event.preventDefault();
    var body = JSON.stringify({
      code: $("code").value.replace(/\s+/g, ""),
      deviceName: $("name").value || "Tablet",
    });
    var xhr = new XMLHttpRequest();
    xhr.open("POST", "/api/pair");
    xhr.setRequestHeader("Content-Type", "application/json");
    xhr.onload = function () {
      var res = parseJson(xhr.responseText) || {};
      if (xhr.status === 200 && res.token) {
        localStorage.setItem(TOKEN_KEY, res.token);
        $("code").value = "";
        backoff = BACKOFF_MIN;
        connect();
      } else if (xhr.status === 429) {
        showPairing(S.locked.replace("{n}", String(res.retryAfterSecs || 30)));
      } else {
        showPairing(S.invalid);
      }
    };
    xhr.onerror = function () {
      showPairing(S.failed);
    };
    xhr.send(body);
  });

  $("name").value = "Tablet";
  addNav(S.sensors);
  go(0, false);
  connect();
  flashNote();
})();
