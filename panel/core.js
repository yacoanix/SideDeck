/* SideDeck panel core: the pure logic of the sensor indicators (no DOM, no network).
 * Plain JavaScript with conservative syntax on purpose (old Android WebViews, no build step).
 * Everything here is display-only: it turns the sensor snapshot the PC sends into numbers and
 * strings, smooths them, places elements on the grid and drives the rolling counters. The tests
 * in src/lib/panel load this file as is. */
(function (root) {
  "use strict";

  /* Display settings. Constants for now; they are the knobs a settings screen would turn. */
  var SETTINGS = {
    animMs: 1000, // duration of every CSS transition and of the rolling numbers ("continuous")
    rolling: true, // numbers count from the old to the new value instead of jumping
    numFps: 30, // upper bound of the shared counter loop (the Android app renders at 20 fps)
    emaAlpha: 0.5, // data smoothing of numeric sensors (1 = off)
    ease: "linear", // "linear" or "ease-out", for the transitions and the rolling numbers
    saving: false, // the app reports that the charger cannot keep up: fewer writes per second
  };
  /* The three animation modes the PC config offers ("animation" in the layout message). */
  var ANIMATIONS = {
    continuous: { animMs: 1000, rolling: true, numFps: 30, ease: "linear" },
    smooth: { animMs: 600, rolling: true, numFps: 15, ease: "ease-out" },
    off: { animMs: 0, rolling: false, numFps: 30, ease: "linear" },
  };
  /* Applies a mode by name; anything unknown means the default. Returns the mode used. */
  function applyAnimation(settings, name) {
    var mode = Object.prototype.hasOwnProperty.call(ANIMATIONS, name) ? name : "continuous";
    var m = ANIMATIONS[mode];
    settings.animMs = m.animMs;
    settings.rolling = m.rolling;
    settings.numFps = m.numFps;
    settings.ease = m.ease;
    return mode;
  }
  /* Progress 0..1 of an animation at linear progress `p`. */
  function easeOf(ease, p) {
    return ease === "ease-out" ? 1 - Math.pow(1 - p, 3) : p;
  }
  var ND = "--"; // a value that is not available
  var DIGIT_EM = 0.6; // width of a tabular digit, in em (generous for Roboto and friends)
  var MIN_FONT = 10;
  var MAX_FONT = 220;

  function clamp(v, lo, hi) {
    return v < lo ? lo : v > hi ? hi : v;
  }
  function isNum(v) {
    return typeof v === "number" && isFinite(v);
  }
  function clean(v) {
    return isNum(v) ? v : null;
  }

  /* ---- i18n ------------------------------------------------------------------------------ */

  var STRINGS = {
    en: {
      connecting: "Connecting...",
      reconnecting: "No connection to the PC. Reconnecting...",
      pairTitle: "This device is not paired. Open the SideDeck app and pair it with the PC.",
      load: "Load",
      dialTemp: "Temperature",
      dialTempShort: "TEMP",
      avg: "avg",
      limPower: "PWR",
      limTemp: "TEMP",
      limVolt: "VOLT",
      limIdle: "IDLE",
      back: "\u2039 Back",
      confirm: "Tap again",
      low1: "1% low",
      low01: "0.1% low",
      frametime: "Frametime",
    },
    es: {
      connecting: "Conectando...",
      reconnecting: "Sin conexi\u00f3n con el PC. Reconectando...",
      pairTitle:
        "Este dispositivo no est\u00e1 emparejado. Abre la app SideDeck y empar\u00e9jalo con el PC.",
      load: "Carga",
      dialTemp: "Temperatura",
      dialTempShort: "TEMP",
      avg: "media",
      limPower: "PWR",
      limTemp: "TEMP",
      limVolt: "VOLT",
      limIdle: "REPOSO",
      back: "\u2039 Atr\u00e1s",
      confirm: "Toca otra vez",
      low1: "1% bajo",
      low01: "0,1% bajo",
      frametime: "Frametime",
    },
  };
  /* Sensors whose name is worth printing next to a secondary value (the others read well alone). */
  var SECONDARY_NAME = {
    "fps.avg": "avg",
    "fps.low": "low1",
    "fps.low01": "low01",
    "fps.ft": "frametime",
  };

  /* ---- sensors: catalogue id -> snapshot value ------------------------------------------ */

  /* One row per catalogue id (src-tauri/src/sensors/catalog.rs; a test keeps them in sync).
   * `get` reads the snapshot the PC sends; `null` means "not available". */
  var SENSORS = {};
  function def(id, kind, dec, unit, get) {
    SENSORS[id] = { kind: kind, dec: dec, unit: unit, get: get || none };
  }
  function none() {
    return null;
  }
  function field(a, b) {
    return function (s) {
      var o = s && s[a];
      return o ? clean(o[b]) : null;
    };
  }
  function scaled(a, b, div) {
    return function (s) {
      var v = field(a, b)(s);
      return v === null ? null : v / div;
    };
  }
  function perCore(key) {
    return function (s) {
      var cores = s && s.cpu && s.cpu.cores;
      if (!Array.isArray(cores)) return null;
      var out = [];
      for (var i = 0; i < cores.length && i < 64; i++) out.push(clean(cores[i] && cores[i][key]));
      return out;
    };
  }
  function text(a, b) {
    return function (s) {
      var o = s && s[a];
      var v = o ? o[b] : null;
      return typeof v === "string" && v ? v : null;
    };
  }
  function limits(s) {
    var l = s && s.gpu && s.gpu.limits;
    if (!l || (l.power == null && l.temp == null && l.voltage == null && l.noLoad == null)) {
      return null;
    }
    var any = l.power === true || l.temp === true || l.voltage === true;
    return {
      power: l.power === true,
      temp: l.temp === true,
      volt: l.voltage === true,
      idle: !any && l.noLoad === true, // "idle" only explains an otherwise empty list
    };
  }
  function disks(s) {
    return s && s.system && Array.isArray(s.system.disks) ? s.system.disks : [];
  }
  function mainDisk(s) {
    var list = disks(s);
    for (var i = 0; i < list.length; i++) if (list[i] && list[i].system) return list[i];
    return list.length ? list[0] : null;
  }

  def("gpu.temp", "num", 0, "\u00b0C", field("gpu", "temp"));
  def("gpu.load", "num", 0, "%", field("gpu", "load"));
  def("gpu.clock", "num", 0, "MHz", field("gpu", "coreClock"));
  def("gpu.memclock", "num", 0, "MHz", field("gpu", "memClock"));
  def("gpu.power", "num", 0, "W", field("gpu", "power"));
  def("gpu.fan", "num", 0, "%", field("gpu", "fanPct"));
  def("gpu.fanrpm", "num", 0, "rpm", field("gpu", "fanRpm"));
  def("gpu.vram", "num", 1, "GB", scaled("gpu", "vramUsed", 1024));
  def("gpu.limits", "flags", 0, "", limits);
  def("gpu.name", "text", 0, "", text("gpu", "name"));
  def("gpu.hot", "num", 0, "\u00b0C");
  def("gpu.memtemp", "num", 0, "\u00b0C");
  def("cpu.temp", "num", 0, "\u00b0C", field("cpu", "temp"));
  def("cpu.load", "num", 0, "%", field("cpu", "load"));
  def("cpu.clock", "num", 0, "MHz", field("cpu", "clock"));
  def("cpu.power", "num", 0, "W", field("cpu", "power"));
  def("cpu.cores", "multi", 0, "%", perCore("load"));
  def("cpu.cores.temp", "multi", 0, "\u00b0C", perCore("temp"));
  def("cpu.cores.clock", "multi", 0, "MHz", perCore("clock"));
  def("cpu.name", "text", 0, "", text("cpu", "name"));
  def("cpu.pkg", "num", 0, "\u00b0C");
  def("cpu.ccdp", "num", 0, "W");
  def("ram", "num", 1, "GB", scaled("ram", "usedMb", 1024));
  def("fps", "num", 0, "FPS", field("fps", "value"));
  def("fps.app", "text", 0, "", text("fps", "app"));
  def("fps.avg", "num", 0, "FPS", field("fps", "avg"));
  def("fps.low", "num", 0, "FPS", field("fps", "low"));
  def("fps.low01", "num", 0, "FPS");
  def("fps.ft", "num", 1, "ms");
  def("sys.dr", "num", 0, "MB/s", field("system", "diskRead"));
  def("sys.dw", "num", 0, "MB/s", field("system", "diskWrite"));
  def("sys.free", "num", 0, "GB", function (s) {
    var d = mainDisk(s);
    return d ? clean(d.freeGb) : null;
  });
  def("sys.disks", "multi", 0, "%", function (s) {
    var out = [];
    var list = disks(s);
    for (var i = 0; i < list.length && i < 64; i++) {
      var d = list[i] || {};
      out.push(
        isNum(d.totalGb) && d.totalGb > 0 && isNum(d.freeGb)
          ? clamp(((d.totalGb - d.freeGb) / d.totalGb) * 100, 0, 100)
          : null,
      );
    }
    return out;
  });
  def("sys.nd", "num", 0, "Mb/s", field("system", "netDown"));
  def("sys.nu", "num", 0, "Mb/s", field("system", "netUp"));
  def("sys.up", "num", 0, "h", field("system", "uptimeHours"));
  def("sys.clock", "text", 0, ""); // filled from the tablet's own clock, see resolve()

  /* Real totals that replace an indicator's configured maximum (GB). */
  var TOTALS = {
    ram: scaled("ram", "totalMb", 1024),
    "gpu.vram": scaled("gpu", "vramTotal", 1024),
  };

  function pad2(n) {
    return (n < 10 ? "0" : "") + n;
  }
  /* "HH:MM" of the tablet's own clock. */
  function clockText(date) {
    return pad2(date.getHours()) + ":" + pad2(date.getMinutes());
  }

  /* Every catalogue sensor of one snapshot: `{ v: { id: value }, max: { id: total } }`.
   * `snap` may be missing or partial (an older PC build); then the values are `null`. */
  function resolve(snap, now) {
    var v = {};
    var max = {};
    for (var id in SENSORS) {
      if (Object.prototype.hasOwnProperty.call(SENSORS, id)) v[id] = SENSORS[id].get(snap || null);
    }
    v["sys.clock"] = clockText(now || new Date());
    for (var t in TOTALS) {
      if (Object.prototype.hasOwnProperty.call(TOTALS, t)) {
        var total = TOTALS[t](snap || null);
        max[t] = total !== null && total > 0 ? total : null;
      }
    }
    return { v: v, max: max };
  }

  /* ---- data smoothing --------------------------------------------------------------------- */

  /* Exponential moving average. `prev` null (first value, or after a gap) starts at `next`. */
  function ema(prev, next, alpha) {
    if (!isNum(next)) return null;
    if (!isNum(prev)) return next;
    return prev + (next - prev) * alpha;
  }
  /* Sensors that must show the raw reading: the flags, and the average and the 1% / 0.1% lows
   * (already computed over many frames). Text sensors are not numbers and pass through. */
  function noSmoothing(id) {
    return id === "gpu.limits" || id === "fps.avg" || id.indexOf("fps.low") === 0;
  }
  /* A stateful filter over `resolve().v` maps. */
  function makeSmoother(alpha) {
    var prev = {};
    return function (values) {
      var out = {};
      for (var id in values) {
        if (!Object.prototype.hasOwnProperty.call(values, id)) continue;
        var row = SENSORS[id];
        var raw = values[id];
        if (!row || noSmoothing(id) || (row.kind !== "num" && row.kind !== "multi")) {
          out[id] = raw;
        } else if (row.kind === "num") {
          out[id] = prev[id] = ema(prev[id], raw, alpha);
        } else if (Array.isArray(raw)) {
          var old = Array.isArray(prev[id]) && prev[id].length === raw.length ? prev[id] : [];
          var list = [];
          for (var i = 0; i < raw.length; i++) list.push(ema(old[i], raw[i], alpha));
          out[id] = prev[id] = list;
        } else {
          out[id] = prev[id] = null;
        }
      }
      return out;
    };
  }

  /* ---- perceptible movement ------------------------------------------------------------------ */

  /* Every animation frame costs the tablet the same CPU however little it moves, so a needle or
   * bar that would move less than about one device pixel stays where it is. A `step` is that pixel
   * in the unit of the value; 0 means "not measured yet", and then every change counts. */

  /* What goes on screen next. The comparison is with `shown`, what is on screen now, never with
   * the last sample: a slow drift adds up until it is visible, and the error stays under a step. */
  function follow(shown, next, step) {
    return shown === null || Math.abs(next - shown) >= step ? next : shown;
  }
  /* Degrees a needle turns to move its tip, `radius` px from the pivot, by one px. */
  function turnStep(radius) {
    return radius > 0 ? 180 / (Math.PI * radius) : 0;
  }
  /* The share of a bar `length` px long that is one px. */
  function lengthStep(length) {
    return length > 0 ? 1 / length : 0;
  }

  /* ---- small changes in steps ------------------------------------------------------------ */

  /* Every frame costs the tablet the same CPU however little it changes, and a continuous
   * animation draws one per screen refresh for its whole second. A change of only a few device
   * pixels (or digits) is instead written that many times, each one a visible step. Both lists
   * are spaced so that the writes of different elements fall on the same instants. */
  var STEPS = [1, 2, 4, 8, 16];
  var SAVING_STEPS = [1, 2, 5, 10]; // power saving: at most ten frames a second
  /* The writes for a change of `units` pixels or digits; 0 means "animate it continuously". */
  function stepsFor(settings, units) {
    if (!(settings.animMs > 0)) return 0;
    if (!settings.saving && settings.ease !== "linear") return 0; // "smooth" keeps its curve
    var list = settings.saving ? SAVING_STEPS : STEPS;
    for (var i = 0; i < list.length; i++) if (units <= list[i] + 1e-6) return list[i];
    return settings.saving ? list[list.length - 1] : 0;
  }

  var BATCH_MS = 30; // moves started this close together share their instants
  var EARLY_MS = 4; // a timer that fires this much early still counts

  /* Writes stepped changes on one shared timer, which only runs while a write is due. A job
   * belongs to an `owner`; a new one replaces it. `later`, `cancel` and `clock` are injected so
   * the tests can drive time by hand. */
  function makeStepper(settings, later, cancel, clock) {
    var jobs = [];
    var timer = null;
    var due = Infinity;
    var batch = -1e9;

    function when(job) {
      return job.t0 + (job.k * job.dur) / job.n;
    }
    function progress(job) {
      return easeOf(job.ease, job.k / job.n);
    }
    function stop(owner) {
      for (var i = jobs.length - 1; i >= 0; i--) if (jobs[i].owner === owner) jobs.splice(i, 1);
    }
    function schedule() {
      var next = Infinity;
      for (var i = 0; i < jobs.length; i++) next = Math.min(next, when(jobs[i]));
      if (next === due) return;
      if (timer !== null) cancel(timer);
      due = next;
      timer = next === Infinity ? null : later(tick, Math.max(0, next - clock()));
    }
    function tick() {
      timer = null;
      due = Infinity;
      var now = clock() + EARLY_MS;
      for (var i = jobs.length - 1; i >= 0; i--) {
        var job = jobs[i];
        var k = job.k;
        while (job.k < job.n && now >= when(job)) job.k++;
        if (job.k !== k) job.run(progress(job));
        if (job.k >= job.n) jobs.splice(i, 1);
      }
      schedule();
    }

    return {
      /* Calls `run(progress)` `n` times over one animation, the first one right away. */
      move: function (owner, n, run) {
        stop(owner);
        var now = clock();
        if (now - batch > BATCH_MS) batch = now;
        var job = {
          owner: owner,
          n: n,
          k: 1,
          t0: batch,
          dur: settings.animMs,
          ease: settings.ease,
          run: run,
        };
        run(progress(job));
        if (n > 1) jobs.push(job);
        schedule();
      },
      stop: function (owner) {
        stop(owner);
        schedule();
      },
      clear: function () {
        jobs.length = 0;
        schedule();
      },
      pending: function () {
        return jobs.length;
      },
    };
  }

  /* ---- number formatting and rolling counters -------------------------------------------- */

  function fmt(v, dec) {
    return isNum(v) ? v.toFixed(dec) : ND;
  }
  /* Characters of the widest value a sensor range can show (used to reserve width). */
  function widestChars(min, max, dec) {
    return Math.max(fmt(min, dec).length, fmt(max, dec).length, ND.length);
  }
  /* Where a counter is `now`, going linearly from `from` to `to` during `dur` ms from `t0`. */
  function counterAt(from, to, t0, dur, now, ease) {
    if (!(dur > 0)) return to;
    return from + (to - from) * easeOf(ease, clamp((now - t0) / dur, 0, 1));
  }

  /* The rolling numbers. A counter owns a text node (anything with `nodeValue`); the manager
   * owns ONE frame loop that runs only while counters are in flight and is capped at
   * `settings.numFps`. Text is written only when the shown string changes. `raf` and `clock`
   * are injected so the tests can drive time by hand. With a `stepper`, a roll of only a few
   * digits is written in steps on its timer instead. */
  function makeCounters(settings, raf, clock, stepper) {
    var active = [];
    var pending = 0;
    var last = -1e9;
    var writes = 0;

    function show(c) {
      var s = c.pre + fmt(c.cur, c.dec) + c.suf;
      if (s !== c.shown) {
        c.shown = s;
        c.tn.nodeValue = s;
        writes++;
      }
    }
    function stop(c) {
      var at = active.indexOf(c);
      if (at >= 0) active.splice(at, 1);
      if (stepper) stepper.stop(c);
    }
    /* Rolls `c` in steps if it moves few enough digits. */
    function inSteps(c, v) {
      if (!stepper || !isNum(c.cur)) return false;
      var scale = Math.pow(10, c.dec);
      var n = stepsFor(settings, Math.abs(Math.round(v * scale) - Math.round(c.cur * scale)) || 1);
      if (!n) return false;
      stop(c);
      var from = c.cur;
      c.to = v;
      stepper.move(c, n, function (p) {
        c.cur = from + (v - from) * p;
        show(c);
      });
      return true;
    }
    function frame(t) {
      pending = 0;
      if (t - last >= 1000 / settings.numFps - 4) {
        last = t;
        for (var i = active.length - 1; i >= 0; i--) {
          var c = active[i];
          c.cur = counterAt(c.from, c.to, c.t0, settings.animMs, t, settings.ease);
          // Once it reads like its target, the rest of the roll would write nothing.
          if (t - c.t0 >= settings.animMs || fmt(c.cur, c.dec) === fmt(c.to, c.dec)) {
            c.cur = c.to;
            active.splice(i, 1);
          }
          show(c);
        }
      }
      if (active.length) pending = raf(frame);
    }

    return {
      create: function (tn, dec, pre, suf) {
        return {
          tn: tn,
          dec: dec,
          pre: pre || "",
          suf: suf || "",
          cur: null,
          from: 0,
          to: null,
          t0: 0,
          shown: null,
        };
      },
      /* Moves counter `c` to `v` (null = not available); `suf` optionally changes its suffix;
       * `snap` jumps without rolling. */
      set: function (c, v, suf, snap) {
        if (suf !== undefined && suf !== null) c.suf = suf;
        if (!isNum(v)) {
          stop(c);
          c.cur = c.to = null;
          show(c);
          return;
        }
        if (!settings.rolling || snap || !isNum(c.cur) || !(settings.animMs > 0)) {
          stop(c);
          c.cur = c.to = v;
          show(c);
          return;
        }
        if (fmt(v, c.dec) + c.suf === c.shown) {
          stop(c); // it already reads like this: nothing to roll
          c.cur = c.to = v;
          return;
        }
        if (v === c.to) {
          if (active.indexOf(c) < 0) show(c); // only the suffix may have changed
          return;
        }
        if (inSteps(c, v)) return;
        stop(c);
        c.from = c.cur;
        c.to = v;
        c.t0 = clock();
        active.push(c);
        if (!pending) pending = raf(frame);
      },
      /* Forget every counter in flight (the layout was rebuilt). */
      clear: function () {
        active.length = 0;
        if (stepper) stepper.clear();
      },
      inFlight: function () {
        return active.length;
      },
      writes: function () {
        return writes;
      },
    };
  }

  /* ---- zones, fractions, geometry -------------------------------------------------------- */

  /* Where a value sits on its scale, 0..1. */
  function frac(v, min, max) {
    if (!isNum(v)) return 0;
    var span = max - min;
    return clamp((v - min) / (span === 0 ? 1 : span), 0, 1);
  }
  /* "hot" at or past `red`, "cau" at or past `warn`, "" otherwise. */
  function zoneOf(v, warn, red) {
    if (!isNum(v)) return "";
    if (isNum(red) && v >= red) return "hot";
    if (isNum(warn) && v >= warn) return "cau";
    return "";
  }
  function niceStep(range) {
    var raw = range / 5;
    var m = Math.pow(10, Math.floor(Math.log(raw) / Math.LN10));
    var n = raw / m;
    return (n <= 1 ? 1 : n <= 2 ? 2 : n <= 5 ? 5 : 10) * m;
  }
  function polar(cx, cy, r, deg) {
    var a = (deg * Math.PI) / 180;
    return [cx + r * Math.cos(a), cy + r * Math.sin(a)];
  }
  /* SVG path of the arc from angle `a0` to `a1` (degrees, clockwise from 3 o'clock). */
  function arcPath(r, a0, a1, cx, cy) {
    var p0 = polar(cx, cy, r, a0);
    var p1 = polar(cx, cy, r, a1);
    return (
      "M" +
      p0[0].toFixed(2) +
      " " +
      p0[1].toFixed(2) +
      "A" +
      r +
      " " +
      r +
      " 0 " +
      (a1 - a0 > 180 ? 1 : 0) +
      " 1 " +
      p1[0].toFixed(2) +
      " " +
      p1[1].toFixed(2)
    );
  }
  /* Dials sweep 270 degrees, from the lower left (135) over the top to the lower right (405). */
  function needleAngle(f) {
    return 135 + 270 * f;
  }
  /* Points of a sparkline in a `w` x `h` box (null values repeat the previous one). */
  function sparkPath(buf, min, max, w, h) {
    var out = "";
    var last = min;
    for (var i = 0; i < buf.length; i++) {
      var v = isNum(buf[i]) ? buf[i] : last;
      last = v;
      var x = buf.length > 1 ? (i * w) / (buf.length - 1) : 0;
      var y = h - 2 - frac(v, min, max) * (h - 4);
      out += (i ? "L" : "M") + x.toFixed(1) + " " + y.toFixed(1);
    }
    return out;
  }
  /* How many of `n` LEDs are lit at fraction `f`. */
  function ledsLit(f, n) {
    return Math.round(clamp(f, 0, 1) * n);
  }

  /* ---- grid placement and number sizing --------------------------------------------------- */

  function isCell(v) {
    return typeof v === "number" && isFinite(v) && Math.floor(v) === v && v >= 0;
  }
  /* Cells covered by element number `index` of a page `columns` wide. An element with all four
   * of x, y, w, h is placed there; otherwise (legacy buttons) it takes the next cell by index,
   * exactly like the PC's validator does. */
  function place(item, index, columns) {
    if (
      item &&
      isCell(item.x) &&
      isCell(item.y) &&
      isCell(item.w) &&
      isCell(item.h) &&
      item.w > 0 &&
      item.h > 0
    ) {
      return { x: item.x, y: item.y, w: item.w, h: item.h };
    }
    var cols = Math.max(1, columns | 0);
    return { x: index % cols, y: Math.floor(index / cols), w: 1, h: 1 };
  }
  /* CSS `grid-column` / `grid-row` values for a placement. */
  function cssArea(p) {
    return { column: p.x + 1 + " / span " + p.w, row: p.y + 1 + " / span " + p.h };
  }
  /* Largest font size (px) at which `chars` tabular digits plus the unit fit a `w` x `h` box.
   * `unit` is "inline" (beside the value), "below" or "" (none); `unitChars` its length. */
  function fitFont(w, h, chars, unit, unitChars) {
    if (!(w > 0) || !(h > 0)) return MIN_FONT;
    var wEm = Math.max(1, chars) * DIGIT_EM;
    var hEm = 1;
    if (unit === "inline") wEm += (unitChars || 0) * DIGIT_EM * 0.4 + 0.25;
    else if (unit === "below") hEm += 0.5;
    return clamp(Math.floor(Math.min(w / wEm, h / hEm)), MIN_FONT, MAX_FONT);
  }

  /* Button images pushed by the PC: only a 64-hex id and base64 of a PNG become a data: URI. */
  var IMAGE_ID_RE = /^[0-9a-f]{64}$/;
  var BASE64_RE = /^[A-Za-z0-9+/]+={0,2}$/;
  var MAX_IMAGE_BASE64 = 350000; // the PC stores at most 256 KiB per image
  function isImageId(v) {
    return typeof v === "string" && IMAGE_ID_RE.test(v);
  }
  function imageUri(data) {
    if (
      typeof data !== "string" ||
      data.length > MAX_IMAGE_BASE64 ||
      data.length % 4 !== 0 ||
      data.indexOf("iVBORw0KGgo") !== 0 || // the PNG signature
      !BASE64_RE.test(data)
    ) {
      return null;
    }
    return "data:image/png;base64," + data;
  }

  /* Burn-in pixel shift: the closed path walked around the square of side 2 * radius, one unit
   * (a device pixel) on one axis per step, including from the last position back to the first. */
  function shiftPath(radius) {
    var path = [];
    var i;
    for (i = -radius; i < radius; i++) path.push([i, -radius]);
    for (i = -radius; i < radius; i++) path.push([radius, i]);
    for (i = radius; i > -radius; i--) path.push([i, radius]);
    for (i = radius; i > -radius; i--) path.push([-radius, i]);
    return path;
  }

  /* Amplitude in device pixels: 3 CSS px, and never under 4 device pixels. */
  function shiftRadius(dpr) {
    return Math.max(4, Math.round(3 * dpr));
  }

  /* Automatic page switching. The PC only says which page id it wants (or null); `host` moves the
   * screens. `back` is the place to return to, set exactly while a page shown this way is still
   * the user's screen; `acted` is the last wish dealt with, so a page the user left by hand is
   * not forced on them again until the wish changes. While `host.busy()` (a finger is down)
   * nothing moves; `apply` is called again afterwards. */
  function makeAutoPage(host) {
    var want = null;
    var acted = null;
    var back = null;
    function apply() {
      if (want === acted || host.busy()) return;
      if (want === null) {
        if (back) host.restore(back);
        back = null;
      } else {
        if (!host.has(want)) return; // waits for the layout that has it
        if (!back) back = host.place();
        host.show(want);
      }
      acted = want;
    }
    return {
      set: function (id) {
        want = id;
        apply();
      },
      apply: apply,
      /* The user changed page. A wish still held back by that same gesture loses to it. */
      manual: function () {
        back = null;
        if (host.busy()) acted = want;
      },
      /* The screens were rebuilt. */
      layout: function () {
        if (back) back.folders = []; // they belonged to the old layout
        if (acted !== null && !host.has(acted)) {
          if (back) host.restore(back);
          back = null;
          acted = null;
        } else if (back) {
          host.show(acted); // it may have moved
        }
        apply();
      },
    };
  }

  /* The page with this id, folder pages included, or null. */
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

  /* Where the user was, in a new list of pages: the index of the page `pageId` (`fallback` if it
   * is gone) and the pages of the open folders that still exist. */
  function samePlace(list, pageId, folderIds, fallback) {
    var index = fallback;
    for (var i = 0; i < list.length; i++) if (list[i].id === pageId) index = i;
    var folders = [];
    for (var f = 0; f < folderIds.length; f++) {
      var page = findPage(list, folderIds[f]);
      if (!page) break;
      folders.push(page);
    }
    return { index: index, folders: folders };
  }

  root.SDCore = {
    findPage: findPage,
    samePlace: samePlace,
    makeAutoPage: makeAutoPage,
    shiftPath: shiftPath,
    shiftRadius: shiftRadius,
    isImageId: isImageId,
    imageUri: imageUri,
    SETTINGS: SETTINGS,
    ANIMATIONS: ANIMATIONS,
    applyAnimation: applyAnimation,
    STRINGS: STRINGS,
    SECONDARY_NAME: SECONDARY_NAME,
    SENSORS: SENSORS,
    ND: ND,
    clamp: clamp,
    resolve: resolve,
    clockText: clockText,
    ema: ema,
    makeSmoother: makeSmoother,
    noSmoothing: noSmoothing,
    fmt: fmt,
    widestChars: widestChars,
    counterAt: counterAt,
    follow: follow,
    turnStep: turnStep,
    lengthStep: lengthStep,
    stepsFor: stepsFor,
    makeStepper: makeStepper,
    makeCounters: makeCounters,
    frac: frac,
    zoneOf: zoneOf,
    niceStep: niceStep,
    polar: polar,
    arcPath: arcPath,
    needleAngle: needleAngle,
    sparkPath: sparkPath,
    ledsLit: ledsLit,
    place: place,
    cssArea: cssArea,
    fitFont: fitFont,
  };
})(typeof window !== "undefined" ? window : this);
