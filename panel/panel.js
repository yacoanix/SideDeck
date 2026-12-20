/* SideDeck panel: pairing, authenticated WebSocket and a plain sensor list.
 * Plain JavaScript on purpose (no framework, no build step) and conservative syntax so it runs
 * on old Android WebViews. The panel only ever sends its own token; it never sends commands. */
(function () {
  "use strict";

  var TOKEN_KEY = "sidedeck.token";
  var CLOSE_POLICY = 1008;
  var BACKOFF_MIN = 1000;
  var BACKOFF_MAX = 30000;

  var STRINGS = {
    en: {
      connecting: "Connecting...",
      connected: "Connected",
      reconnecting: "Disconnected. Retrying...",
      pairTitle: "Enter the pairing code shown on the PC",
      code: "Pairing code",
      deviceName: "Device name",
      pair: "Pair",
      invalid: "Wrong or expired code.",
      locked: "Too many attempts. Try again in {n} s.",
      failed: "Could not reach the PC.",
      gpu: "GPU",
      gpuTemp: "GPU temperature",
      gpuLoad: "GPU load",
      gpuClock: "GPU clock",
      vram: "VRAM",
      cpu: "CPU",
      cpuTemp: "CPU temperature",
      cpuLoad: "CPU load",
      ram: "RAM",
      fps: "FPS",
      noData: "-",
    },
    es: {
      connecting: "Conectando...",
      connected: "Conectado",
      reconnecting: "Desconectado. Reintentando...",
      pairTitle: "Introduce el c\u00f3digo de emparejamiento que muestra el PC",
      code: "C\u00f3digo de emparejamiento",
      deviceName: "Nombre del dispositivo",
      pair: "Emparejar",
      invalid: "C\u00f3digo incorrecto o caducado.",
      locked: "Demasiados intentos. Reint\u00e9ntalo en {n} s.",
      failed: "No se pudo contactar con el PC.",
      gpu: "GPU",
      gpuTemp: "Temperatura GPU",
      gpuLoad: "Carga GPU",
      gpuClock: "Reloj GPU",
      vram: "VRAM",
      cpu: "CPU",
      cpuTemp: "Temperatura CPU",
      cpuLoad: "Carga CPU",
      ram: "RAM",
      fps: "FPS",
      noData: "-",
    },
  };
  var lang = (navigator.language || "en").slice(0, 2) === "es" ? "es" : "en";
  var S = STRINGS[lang];
  document.documentElement.lang = lang;

  function $(id) {
    return document.getElementById(id);
  }

  var statusEl = $("status");
  var pairForm = $("pair");
  var sensorsEl = $("sensors");
  var socket = null;
  var backoff = BACKOFF_MIN;
  var retryTimer = 0;
  var wakeLock = null;

  function parseJson(text) {
    try {
      return JSON.parse(text);
    } catch (err) {
      return null;
    }
  }

  function setStatus(text, warn) {
    statusEl.textContent = text;
    statusEl.className = warn ? "warn" : "";
  }

  /* ---- sensor rows ------------------------------------------------------------------- */

  function num(v, digits, unit) {
    if (v === null || v === undefined) return S.noData;
    return v.toFixed(digits) + (unit ? " " + unit : "");
  }

  var ROWS = [
    [
      S.gpu,
      function (d) {
        return d.gpu.name || S.noData;
      },
    ],
    [
      S.gpuTemp,
      function (d) {
        return num(d.gpu.temp, 0, "\u00b0C");
      },
    ],
    [
      S.gpuLoad,
      function (d) {
        return num(d.gpu.load, 0, "%");
      },
    ],
    [
      S.gpuClock,
      function (d) {
        return num(d.gpu.coreClock, 0, "MHz");
      },
    ],
    [
      S.vram,
      function (d) {
        return d.gpu.vramUsed === null
          ? S.noData
          : num(d.gpu.vramUsed, 0) + " / " + num(d.gpu.vramTotal, 0, "MB");
      },
    ],
    [
      S.cpu,
      function (d) {
        return d.cpu.name || S.noData;
      },
    ],
    [
      S.cpuTemp,
      function (d) {
        return num(d.cpu.temp, 0, "\u00b0C");
      },
    ],
    [
      S.cpuLoad,
      function (d) {
        return num(d.cpu.load, 0, "%");
      },
    ],
    [
      S.ram,
      function (d) {
        return d.ram.usedMb === null ? S.noData : d.ram.usedMb + " / " + d.ram.totalMb + " MB";
      },
    ],
    [
      S.fps,
      function (d) {
        return d.fps.value === null
          ? S.noData
          : num(d.fps.value, 0) + (d.fps.app ? " (" + d.fps.app + ")" : "");
      },
    ],
  ];
  var valueCells = [];

  function buildRows() {
    for (var i = 0; i < ROWS.length; i++) {
      var dt = document.createElement("dt");
      dt.textContent = ROWS[i][0];
      var dd = document.createElement("dd");
      dd.textContent = S.noData;
      sensorsEl.appendChild(dt);
      sensorsEl.appendChild(dd);
      valueCells.push(dd);
    }
  }

  function renderSensors(data) {
    for (var i = 0; i < ROWS.length; i++) {
      valueCells[i].textContent = ROWS[i][1](data);
    }
  }

  /* ---- screen wake lock ------------------------------------------------------------ */

  function requestWakeLock() {
    if (!navigator.wakeLock || wakeLock) return;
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
  document.addEventListener("visibilitychange", function () {
    if (document.visibilityState === "visible") requestWakeLock();
  });

  /* ---- pixel shift (burn-in protection): a few pixels every minute ---------------- */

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

  /* ---- connection ------------------------------------------------------------------ */

  function showPairing(errorText) {
    sensorsEl.hidden = true;
    pairForm.hidden = false;
    setStatus(S.pairTitle, false);
    $("pair-error").textContent = errorText || "";
  }

  function scheduleReconnect() {
    setStatus(S.reconnecting, true);
    clearTimeout(retryTimer);
    var delay = backoff + Math.floor(Math.random() * 500);
    backoff = Math.min(backoff * 2, BACKOFF_MAX);
    retryTimer = setTimeout(connect, delay);
  }

  function connect() {
    var token = localStorage.getItem(TOKEN_KEY);
    if (!token) {
      showPairing("");
      return;
    }
    pairForm.hidden = true;
    setStatus(S.connecting, false);
    var ws = new WebSocket("ws://" + location.host + "/ws");
    socket = ws;
    ws.onopen = function () {
      ws.send(JSON.stringify({ type: "hello", token: token }));
    };
    ws.onmessage = function (event) {
      var msg = parseJson(event.data);
      if (!msg) return;
      if (msg.type === "sensors") {
        if (sensorsEl.hidden) {
          sensorsEl.hidden = false;
          setStatus(S.connected, false);
          backoff = BACKOFF_MIN;
          requestWakeLock();
        }
        renderSensors(msg.data);
      }
    };
    ws.onclose = function (event) {
      if (socket !== ws) return;
      socket = null;
      sensorsEl.hidden = true;
      if (event.code === CLOSE_POLICY) {
        localStorage.removeItem(TOKEN_KEY);
        showPairing("");
        return;
      }
      scheduleReconnect();
    };
  }

  /* ---- pairing --------------------------------------------------------------------- */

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

  $("code-label").textContent = S.code;
  $("name-label").textContent = S.deviceName;
  $("pair-button").textContent = S.pair;
  $("name").value = "Tablet";
  buildRows();
  connect();
})();
