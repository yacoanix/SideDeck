/* SideDeck panel indicators: draws the display-only sensor widgets of a page.
 * Each style builds its static face once (DOM and SVG, no filters, shadows or gradients); a tick
 * only moves transforms and dash offsets (CSS transitions do the animation), toggles classes and
 * writes text when the shown string changed. An indicator holds no action and sends nothing.
 * Conservative syntax on purpose: it runs on old Android WebViews. */
(function (root) {
  "use strict";

  var C = root.SDCore;
  var SVGNS = "http://www.w3.org/2000/svg";
  var COLOR_RE = /^#(?:[0-9a-fA-F]{3}|[0-9a-fA-F]{6})$/;
  var LEDS = 12;
  var GRAPH_POINTS = 60;
  var MAX_CORES = 64;
  var MAX_TICKS = 40; // a dial never draws more tick marks than this, whatever its range

  var S = C.STRINGS.en;
  var counters = C.makeCounters(
    C.SETTINGS,
    function (f) {
      return root.requestAnimationFrame(f);
    },
    function () {
      return root.performance.now();
    },
  );

  /* ---- tiny DOM helpers --------------------------------------------------------------------- */

  function html(tag, cls, parent) {
    var e = document.createElement(tag);
    if (cls) e.className = cls;
    if (parent) parent.appendChild(e);
    return e;
  }
  function svg(tag, attrs, parent) {
    var e = document.createElementNS(SVGNS, tag);
    for (var k in attrs) {
      if (Object.prototype.hasOwnProperty.call(attrs, k)) e.setAttribute(k, attrs[k]);
    }
    if (parent) parent.appendChild(e);
    return e;
  }
  function textNode(parent, s) {
    var n = document.createTextNode(s || "");
    parent.appendChild(n);
    return n;
  }
  /* Sets the class of `node` to `base` plus `extra`, only when `extra` changed. */
  function setZone(node, base, extra) {
    if (node._z !== extra) {
      node._z = extra;
      node.setAttribute("class", extra ? base + " " + extra : base);
    }
  }
  function setText(tn, s) {
    if (tn.nodeValue !== s) tn.nodeValue = s;
  }
  function suffix(unit) {
    return unit ? " " + unit : "";
  }
  function dec(id) {
    var row = C.SENSORS[id];
    return row ? row.dec : 0;
  }
  function textOf(ctx, id) {
    var v = id ? ctx.v[id] : null;
    return typeof v === "string" ? v : "";
  }
  /* The configured maximum, or the real total of memory sensors when the PC reports it. */
  function maxOf(e, ctx) {
    var total = ctx.max[e.sensor];
    return typeof total === "number" ? total : e.max;
  }
  function header(node, e, withSub) {
    var hd = html("div", "hd", node);
    textNode(html("span", "lb0", hd), e.label);
    var sub = null;
    if (withSub && e.subtitle) sub = textNode(html("span", "sub", hd), "");
    return { hd: hd, sub: sub };
  }
  function liveValue(parent, cls, e, sensor, pre, suf) {
    var tn = textNode(html("span", cls, parent), "");
    return counters.create(tn, dec(sensor), pre, suf);
  }

  /* ---- needle: analog dial, optional load beside it ----------------------------------------- */

  function buildNeedle(e, node) {
    var mode = e.load ? e.load.mode : "";
    var loadId = e.load ? e.load.sensor : "";
    var r = mode === "arc" ? 80 : 90;
    var head = header(node, e, true);
    var body = html("div", "gbody", node);
    var dial = svg("svg", { class: "dial", viewBox: "0 0 200 200" }, body);
    var ring = C.arcPath(r, 135, 405, 100, 100);
    var arcFill = null;
    var miniFill = null;
    var miniCounter = null;
    if (mode === "arc") {
      var outer = C.arcPath(97, 135, 405, 100, 100);
      svg("path", { class: "arcb", d: outer }, dial);
      arcFill = svg("path", { class: "arcf", d: outer, pathLength: "100" }, dial);
    }
    svg("path", { class: "trk", d: ring }, dial);
    var warnAt = e.warnFrom;
    var redAt = e.redFrom;
    var fw = C.frac(warnAt, e.min, e.max);
    var fr = C.frac(redAt, e.min, e.max);
    if (typeof warnAt === "number") {
      svg(
        "path",
        {
          class: "zw",
          d: C.arcPath(
            r,
            C.needleAngle(fw),
            typeof redAt === "number" ? C.needleAngle(fr) : 405,
            100,
            100,
          ),
        },
        dial,
      );
    }
    if (typeof redAt === "number") {
      svg("path", { class: "zr", d: C.arcPath(r, C.needleAngle(fr), 405, 100, 100) }, dial);
    }
    var step = C.niceStep(e.max - e.min || 1);
    var ticks = "";
    var i;
    for (i = 0; i <= MAX_TICKS && e.min + (i * step) / 2 <= e.max + 1e-9; i++) {
      var tv = e.min + (i * step) / 2;
      var tf = C.frac(tv, e.min, e.max);
      var major = i % 2 === 0;
      var a = C.polar(100, 100, r - 13, C.needleAngle(tf));
      var b = C.polar(100, 100, r - (major ? 23 : 19), C.needleAngle(tf));
      ticks +=
        "M" +
        a[0].toFixed(1) +
        " " +
        a[1].toFixed(1) +
        "L" +
        b[0].toFixed(1) +
        " " +
        b[1].toFixed(1);
      if (major) {
        var p = C.polar(100, 100, r - 35, C.needleAngle(tf));
        var tl = svg("text", { class: "tl", x: p[0].toFixed(1), y: p[1].toFixed(1) }, dial);
        textNode(tl, String(Math.round(tv * 10) / 10));
      }
    }
    svg("path", { class: "tk", d: ticks }, dial);
    if (mode === "mini") {
      var small = C.arcPath(17, 135, 405, 100, 136);
      svg("path", { class: "mb", d: small }, dial);
      miniFill = svg("path", { class: "mf", d: small, pathLength: "100" }, dial);
      var miniText = svg("text", { class: "mt", x: "100", y: "136" }, dial);
      miniCounter = counters.create(textNode(miniText, ""), 0, "", "%");
    }
    var nd = svg("g", { class: "nd" }, dial);
    nd.style.transform = "rotate(" + C.needleAngle(0) + "deg)";
    svg("polygon", { points: "90,96.5 " + (100 + r - 12) + ",100 90,103.5" }, nd);
    svg("circle", { class: "hub", cx: "100", cy: "100", r: "7" }, dial);
    var vt = svg("text", { class: "vt", x: "100", y: mode === "mini" ? "193" : "170" }, dial);
    var valueCounter = counters.create(textNode(svg("tspan", {}, vt), ""), dec(e.sensor), "", "");
    var unit = svg("tspan", { class: "u", dx: "4" }, vt);
    textNode(unit, e.unit);

    var sideFill = null;
    var sideCounter = null;
    if (mode === "bar") {
      var side = html("div", "side", body);
      textNode(html("span", "lb0", side), S.load);
      var track = html("div", "vb", side);
      sideFill = html("i", "", track);
      sideCounter = liveValue(side, "sv", e, loadId, "", "%");
    }
    var lastAngle = -1;
    var lastLoad = -1;

    return {
      node: node,
      update: function (ctx) {
        var v = ctx.v[e.sensor];
        var angle = C.needleAngle(C.frac(v, e.min, e.max)).toFixed(1);
        if (angle !== lastAngle) {
          lastAngle = angle;
          nd.style.transform = "rotate(" + angle + "deg)";
        }
        counters.set(valueCounter, v, undefined, ctx.snap);
        setZone(vt, "vt", C.zoneOf(v, warnAt, redAt));
        if (head.sub) setText(head.sub, textOf(ctx, e.subtitle));
        if (!loadId) return;
        var load = ctx.v[loadId];
        var lf = C.frac(load, 0, 100);
        var off = (100 - lf * 100).toFixed(1);
        if (off !== lastLoad) {
          lastLoad = off;
          if (sideFill) sideFill.style.transform = "scaleY(" + lf.toFixed(3) + ")";
          if (arcFill) arcFill.style.strokeDashoffset = off;
          if (miniFill) miniFill.style.strokeDashoffset = off;
        }
        if (sideCounter) counters.set(sideCounter, load, undefined, ctx.snap);
        if (miniCounter) counters.set(miniCounter, load, undefined, ctx.snap);
      },
    };
  }

  /* ---- ring: a closed arc with the value inside ---------------------------------------------- */

  function buildRing(e, node) {
    header(node, e, false);
    var box = html("div", "ringb", node);
    var d = C.arcPath(48, 135, 405, 60, 60);
    var face = svg("svg", { viewBox: "0 0 120 120" }, box);
    svg("path", { class: "trk", d: d }, face);
    var fill = svg("path", { class: "fl", d: d, pathLength: "100" }, face);
    var vt = svg("text", { class: "vt", x: "60", y: "68" }, face);
    var counter = counters.create(textNode(svg("tspan", {}, vt), ""), dec(e.sensor), "", "");
    textNode(svg("tspan", { class: "u", dx: "3" }, vt), e.unit);
    var lastOff = "";
    return {
      node: node,
      update: function (ctx) {
        var v = ctx.v[e.sensor];
        var off = (100 - C.frac(v, e.min, maxOf(e, ctx)) * 100).toFixed(1);
        if (off !== lastOff) {
          lastOff = off;
          fill.style.strokeDashoffset = off;
        }
        counters.set(counter, v, undefined, ctx.snap);
        setZone(fill, "fl", C.zoneOf(v, e.warnFrom, e.redFrom));
      },
    };
  }

  /* ---- leds: a row or column of lamps ---------------------------------------------------------- */

  function buildLeds(e, node) {
    var head = header(node, e, false);
    var counter = liveValue(head.hd, "val", e, e.sensor, "", suffix(e.unit));
    var row = html("div", e.orientation === "vertical" ? "leds v" : "leds", node);
    var lamps = [];
    for (var i = 0; i < LEDS; i++) {
      var at = (i / LEDS) * (e.max - e.min) + e.min;
      var zone =
        typeof e.redFrom === "number" && at >= e.redFrom
          ? " zr"
          : typeof e.warnFrom === "number" && at >= e.warnFrom
            ? " zw"
            : "";
      lamps.push(html("i", "led" + zone, row));
    }
    var lit = -1;
    return {
      node: node,
      update: function (ctx) {
        var v = ctx.v[e.sensor];
        counters.set(counter, v, undefined, ctx.snap);
        var n = C.ledsLit(C.frac(v, e.min, maxOf(e, ctx)), LEDS);
        if (n === lit) return;
        for (var i = 0; i < LEDS; i++) lamps[i].classList.toggle("on", i < n);
        lit = n;
      },
    };
  }

  /* ---- number and text: one big value, sized once at layout time ------------------------------- */

  function buildNumber(e, node, compact) {
    node.className += " num" + (compact ? " tx" : "");
    textNode(html("span", "lb0", node), e.label);
    var sub = e.subtitle ? textNode(html("span", "nsub", node), "") : null;
    var box = html("div", "nr", node);
    var nv = html("span", "nv", box);
    var counter = counters.create(textNode(nv, ""), dec(e.sensor), "", "");
    var chars = C.widestChars(e.min, e.max, dec(e.sensor));
    nv.style.minWidth = chars + "ch";
    var nu = e.unit ? html("span", "nu", box) : null;
    if (nu) textNode(nu, e.unit);
    var second = null;
    if (e.secondary) {
      var line = html("span", "ns", node);
      var key = C.SECONDARY_NAME[e.secondary];
      if (key) textNode(line, S[key] + " ");
      second = liveValue(
        line,
        "",
        e,
        e.secondary,
        "",
        suffix(C.SENSORS[e.secondary] ? C.SENSORS[e.secondary].unit : ""),
      );
    }
    return {
      node: node,
      /* The sizing pair (see fitAll): the largest font that fits, then the font to use. Numbers
       * that sit in the same row of the grid share the smallest size so they look alike. */
      group: compact ? "r" + e.y + ":" + e.h : "",
      measure: function () {
        return C.fitFont(
          box.clientWidth,
          box.clientHeight,
          chars,
          nu ? (compact ? "inline" : "below") : "",
          (e.unit || "").length,
        );
      },
      setFont: function (f) {
        nv.style.fontSize = f + "px";
        if (nu) nu.style.fontSize = Math.max(11, Math.round(f * 0.4)) + "px";
      },
      update: function (ctx) {
        var v = ctx.v[e.sensor];
        counters.set(counter, v, undefined, ctx.snap);
        setZone(nv, "nv", C.zoneOf(v, e.warnFrom, e.redFrom));
        if (sub) setText(sub, textOf(ctx, e.subtitle));
        if (second) counters.set(second, ctx.v[e.secondary], undefined, ctx.snap);
      },
    };
  }

  /* A text sensor (the clock, a device name) shown as the value itself. */
  function buildTextValue(e, node) {
    node.className += " num tx";
    textNode(html("span", "lb0", node), e.label);
    var box = html("div", "nr", node);
    var nv = html("span", "nv txt", box);
    var tn = textNode(nv, "");
    var chars = Math.max(5, C.ND.length);
    return {
      node: node,
      group: "",
      measure: function () {
        return C.fitFont(box.clientWidth, box.clientHeight, chars, "", 0);
      },
      setFont: function (f) {
        nv.style.fontSize = f + "px";
      },
      update: function (ctx) {
        setText(tn, textOf(ctx, e.sensor) || C.ND);
      },
    };
  }

  /* ---- bar ------------------------------------------------------------------------------------------ */

  function buildBar(e, node) {
    var vertical = e.orientation === "vertical";
    node.className += vertical ? " v" : " h";
    var big;
    var track;
    if (vertical) {
      textNode(html("span", "lb0", node), e.label);
      track = html("div", "tr", node);
      big = html("span", "big", node);
    } else {
      var head = header(node, e, false);
      big = html("span", "big", head.hd);
      track = html("div", "tr", node);
    }
    var fill = html("i", "", track);
    var dp = dec(e.sensor);
    var counter = counters.create(textNode(big, ""), dp, "", "");
    var lastScale = "";
    var lastMax = null;
    var tail = "";
    return {
      node: node,
      update: function (ctx) {
        var v = ctx.v[e.sensor];
        var mx = maxOf(e, ctx);
        var s = C.frac(v, e.min, mx).toFixed(3);
        if (s !== lastScale) {
          lastScale = s;
          fill.style.transform = (vertical ? "scaleY(" : "scaleX(") + s + ")";
        }
        setZone(fill, "", C.zoneOf(v, e.warnFrom, e.redFrom));
        if (mx !== lastMax) {
          lastMax = mx;
          tail = " / " + C.fmt(mx, dp) + suffix(e.unit);
        }
        counters.set(counter, v, tail, ctx.snap);
      },
    };
  }

  /* ---- graph: sparkline of the last values ---------------------------------------------------------- */

  function buildGraph(e, node) {
    var head = header(node, e, false);
    var counter = liveValue(head.hd, "val", e, e.sensor, "", suffix(e.unit));
    var face = svg("svg", { viewBox: "0 0 120 40", preserveAspectRatio: "none" }, node);
    svg("line", { class: "gd", x1: "0", x2: "120", y1: "20", y2: "20" }, face);
    if (typeof e.redFrom === "number") {
      var y = (38 - C.frac(e.redFrom, e.min, e.max) * 36).toFixed(1);
      svg("line", { class: "rl", x1: "0", x2: "120", y1: y, y2: y }, face);
    }
    var line = svg("path", { class: "ln" }, face);
    var lastPath = "";
    var buf = [];
    return {
      node: node,
      /* Keeps the history growing even while the page is not on screen. */
      push: function (ctx) {
        buf.push(ctx.v[e.sensor]);
        if (buf.length > GRAPH_POINTS) buf.shift();
      },
      update: function (ctx) {
        if (!buf.length) return;
        var d = C.sparkPath(buf, e.min, e.max, 120, 40);
        if (d !== lastPath) {
          lastPath = d;
          line.setAttribute("d", d);
        }
        counters.set(counter, ctx.v[e.sensor], undefined, ctx.snap);
      },
    };
  }

  /* ---- cores: one bar per CPU thread (or per drive) ----------------------------------------------------- */

  function buildCores(e, node) {
    var head = header(node, e, false);
    var counter = counters.create(
      textNode(html("span", "val", head.hd), ""),
      0,
      S.avg + " ",
      suffix(e.unit),
    );
    var grid = html("div", "cgrid", node);
    var rows = Math.max(1, Math.ceil(e.h / 2));
    var bars = [];
    var lastPct = [];
    var lastZone = [];
    function rebuild(n) {
      grid.textContent = "";
      bars = [];
      lastPct = [];
      lastZone = [];
      grid.style.gridTemplateColumns = "repeat(" + Math.ceil(n / rows) + ",minmax(0,1fr))";
      for (var i = 0; i < n; i++) {
        bars.push(html("i", "", html("div", "cb", grid)));
        lastPct.push(-1);
        lastZone.push("");
      }
    }
    return {
      node: node,
      update: function (ctx) {
        var list = ctx.v[e.sensor];
        if (!Array.isArray(list)) list = [];
        var n = Math.min(list.length, MAX_CORES);
        if (n !== bars.length) rebuild(n);
        var sum = 0;
        var seen = 0;
        for (var i = 0; i < n; i++) {
          var v = list[i];
          if (typeof v === "number") {
            sum += v;
            seen++;
          }
          var pct = Math.round(C.frac(v, e.min, e.max) * 100);
          if (pct !== lastPct[i]) {
            lastPct[i] = pct;
            bars[i].style.transform = "scaleY(" + pct / 100 + ")";
          }
          var zone = C.zoneOf(v, e.warnFrom, e.redFrom);
          if (zone !== lastZone[i]) {
            lastZone[i] = zone;
            bars[i].className = zone;
          }
        }
        counters.set(counter, seen ? sum / seen : null, undefined, ctx.snap);
      },
    };
  }

  /* ---- limits: the GPU performance-limit badges --------------------------------------------------------- */

  function buildLimits(e, node) {
    header(node, e, false);
    var row = html("div", "bds", node);
    var keys = ["power", "temp", "volt", "idle"];
    var names = [S.limPower, S.limTemp, S.limVolt, S.limIdle];
    var badges = [];
    var state = [null, null, null, null];
    for (var i = 0; i < keys.length; i++) {
      var badge = html("span", i === 3 ? "bd idle" : "bd", row);
      textNode(badge, names[i]);
      badges.push(badge);
    }
    return {
      node: node,
      update: function (ctx) {
        var flags = ctx.v[e.sensor] || {};
        for (var i = 0; i < keys.length; i++) {
          var on = flags[keys[i]] === true;
          if (on !== state[i]) {
            state[i] = on;
            badges[i].classList.toggle("on", on);
          }
        }
      },
    };
  }

  /* ---- entry points ---------------------------------------------------------------------------------------------- */

  var BUILDERS = {
    needle: buildNeedle,
    ring: buildRing,
    leds: buildLeds,
    bar: buildBar,
    graph: buildGraph,
    cores: buildCores,
    limits: buildLimits,
  };

  /* Builds the widget of indicator `e` (a validated entry of a page's `indicators`). It is
   * display-only: the returned object has `node`, `update(ctx)` and sometimes `fit()`/`push(ctx)`;
   * `ctx` is `{ v: values by sensor id, max: real totals, snap: jump without rolling }`. */
  function build(e) {
    var node = html("div", "el " + e.style);
    if (typeof e.color === "string" && COLOR_RE.test(e.color))
      node.style.setProperty("--c", e.color);
    var row = C.SENSORS[e.sensor];
    var fixed = BUILDERS[e.style];
    if (e.style === "number" || e.style === "text") {
      return row && row.kind === "text"
        ? buildTextValue(e, node)
        : buildNumber(e, node, e.style === "text");
    }
    if (!fixed) return { node: node, update: function () {} };
    return fixed(e, node);
  }

  /* Sizes the big numbers of a list of built indicators from the boxes they sit in. Called once
   * per layout (and on resize), never per tick. */
  function fitAll(list) {
    var best = {};
    var sizes = [];
    var i;
    for (i = 0; i < list.length; i++) {
      var ind = list[i];
      if (!ind.measure) continue;
      var f = ind.measure();
      sizes.push([ind, f]);
      if (ind.group) best[ind.group] = Math.min(best[ind.group] || f, f);
    }
    for (i = 0; i < sizes.length; i++) {
      var g = sizes[i][0].group;
      sizes[i][0].setFont(g ? best[g] : sizes[i][1]);
    }
  }

  root.SDInd = {
    build: build,
    fitAll: fitAll,
    counters: counters,
    setStrings: function (strings) {
      S = strings;
    },
    /* Switches the animation mode ("continuous", "smooth" or "off") and applies it to the
     * stylesheet (the transitions run in CSS). Returns the mode used. */
    setAnimation: function (name) {
      var mode = C.applyAnimation(C.SETTINGS, name);
      var st = document.documentElement.style;
      st.setProperty("--td", C.SETTINGS.animMs + "ms");
      st.setProperty("--te", C.SETTINGS.ease);
      return mode;
    },
  };
})(typeof window !== "undefined" ? window : this);
