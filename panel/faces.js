/* SideDeck panel dial faces: what each theme's needle gauge looks like.
 * A face is data plus one `draw` function: the shared builder in indicators.js gives it three
 * stacked SVG layers (static face, rotating needle, cap and value) and every number on the dial
 * comes from the indicator (range, warnFrom, redFrom, unit), never from a fixed 0-100 scale.
 * Colours are classes styled by themes.css; only geometry lives here. The "dark" theme has no
 * face: it keeps the original dial of indicators.js.
 * The tube themes ("scope" and "crt") also draw their big figures as strokes instead of text, so
 * this file holds those two tiny digit fonts and the objects that write with them.
 * Conservative syntax on purpose: it runs on old Android WebViews. */
(function (root) {
  "use strict";

  var C = root.SDCore;
  var SVGNS = "http://www.w3.org/2000/svg";
  var THEMES = [
    "dark",
    "sport",
    "classic",
    "classicDay",
    "aviation",
    "hifi",
    "racing",
    "scope",
    "crt",
  ];
  var MAX_LABELS = 24;
  var MAX_MINOR = 120;
  var RACING_SEGMENTS = 45;
  var CRT_SEGMENTS = 30;
  var ids = 0;

  /* An unknown or retired theme name ("terminal") reads as "dark". */
  function themeName(name) {
    return THEMES.indexOf(name) >= 0 ? name : "dark";
  }

  function svg(tag, attrs, parent, text) {
    var e = document.createElementNS(SVGNS, tag);
    for (var k in attrs) {
      if (Object.prototype.hasOwnProperty.call(attrs, k)) e.setAttribute(k, attrs[k]);
    }
    if (text !== undefined) e.textContent = text;
    if (parent) parent.appendChild(e);
    return e;
  }
  function path(parent, cls, d, width) {
    var a = { class: cls, d: d };
    if (width) a["stroke-width"] = width;
    return svg("path", a, parent);
  }
  function circle(parent, cls, cx, cy, r, extra) {
    var a = { class: cls, cx: cx, cy: cy, r: r };
    for (var k in extra) a[k] = extra[k];
    return svg("circle", a, parent);
  }
  function label(parent, cls, x, y, size, text) {
    return svg(
      "text",
      { class: cls, x: x.toFixed(1), y: y.toFixed(1), "font-size": size },
      parent,
      text,
    );
  }
  /* A gradient whose stop colours come from the theme (classes g0, g1... in themes.css).
   * Returns the `url(#...)` reference. */
  function gradient(parent, type, name, attrs, offsets) {
    var id = "sdg" + ++ids;
    var a = { id: id };
    for (var k in attrs) a[k] = attrs[k];
    var g = svg(type + "Gradient", a, svg("defs", {}, parent));
    for (var i = 0; i < offsets.length; i++) {
      svg("stop", { class: name + i, offset: offsets[i] }, g);
    }
    return "url(#" + id + ")";
  }

  /* ---- stroke figures ------------------------------------------------------------------------ */

  /* Glyphs in a box 40 wide and 70 high, absolute M, L, H, V, C, S and Z commands only (see
   * `shift`). `round` is the wire of an oscilloscope beam, `angular` a vector monitor's. Only the
   * characters a number reads as; units and names stay ordinary text. */
  var GLYPHS = {
    round: {
      0: "M20 2C8 2 4 18 4 35S8 68 20 68S36 52 36 35S32 2 20 2Z",
      1: "M10 15L23 2V68",
      2: "M5 18C6 7 12 2 20 2C30 2 35 9 35 18C35 31 16 46 4 68H37",
      3: "M6 10C9 5 14 2 20 2C29 2 34 8 34 17C34 27 26 33 16 33C27 33 36 40 36 50C36 61 29 68 19 68C12 68 7 65 4 59",
      4: "M29 68V2L3 49H38",
      5: "M33 2H9L7 32C11 29 15 27 20 27C30 27 36 35 36 47C36 60 29 68 19 68C12 68 7 65 4 60",
      6: "M31 3C16 9 4 27 4 47C4 60 11 68 20 68C29 68 36 60 36 49C36 38 29 30 21 30C13 30 6 35 4 43",
      7: "M4 2H36L14 68",
      8: "M20 2C12 2 7 8 7 17S12 33 20 33S33 26 33 17S28 2 20 2ZM20 33C11 33 4 40 4 50S10 68 20 68S36 60 36 50S29 33 20 33Z",
      9: "M36 27C34 35 27 40 19 40C11 40 4 33 4 22C4 10 11 2 20 2C29 2 36 10 36 23C36 43 24 61 9 67",
    },
    angular: {
      0: "M0 2H40V68H0Z",
      1: "M10 13L20 2V68M10 68H30",
      2: "M0 2H40V35H0V68H40",
      3: "M0 2H40V68H0M10 35H40",
      4: "M0 2V35H40M40 2V68",
      5: "M40 2H0V35H40V68H0",
      6: "M40 2H0V68H40V35H0",
      7: "M0 2H40V68",
      8: "M0 2H40V68H0ZM0 35H40",
      9: "M40 35H0V2H40V68H0",
    },
  };
  var SIGNS = {
    ".": ["M9 66L11 68", 20],
    ":": ["M9 22L11 24M9 50L11 52", 20],
    "-": ["M6 38H34", 40],
    "/": ["M34 2L6 68", 40],
    " ": ["", 22],
  };
  var GAP = { round: 14, angular: 18 };
  var LINE = 80; // height of the box a figure is laid out in: the glyph plus room for its glow

  /* `d` moved `dx` to the right: the x of every point and the H arguments; V stays. */
  function shift(d, dx) {
    var out = "";
    var cmd = "";
    var odd = false;
    var tokens = d.match(/[A-Z]|-?[\d.]+/g) || [];
    for (var i = 0; i < tokens.length; i++) {
      var t = tokens[i];
      if (t >= "A") {
        cmd = t;
        odd = false;
        out += t;
        continue;
      }
      var x = cmd !== "V" && (cmd === "H" || !odd);
      odd = !odd;
      out += (x ? Number(t) + dx : t) + " ";
    }
    return out;
  }

  /* The strokes of `text` as one path, and its width in glyph units. */
  function strokes(font, text) {
    var d = "";
    var x = 0;
    for (var i = 0; i < text.length; i++) {
      var c = text.charAt(i);
      var digit = c >= "0" && c <= "9";
      var sign = SIGNS[c] || SIGNS[" "];
      var glyph = digit ? GLYPHS[font][c] : sign[0];
      if (glyph) d += shift(glyph, x);
      x += (digit ? 40 : sign[1]) + GAP[font];
    }
    return { d: d, width: Math.max(0, x - GAP[font]) };
  }
  function digitsWidth(font, chars) {
    return chars * (40 + GAP[font]) - GAP[font];
  }

  /* Something a rolling counter can write to (it has `nodeValue`) that draws strokes into the
   * group `g`: a wide faint path under a thin bright one. `place(width)` positions the group for
   * what it now reads. */
  function writer(g, font, place) {
    var glow = svg("path", { class: "glow" }, g);
    var core = svg("path", { class: "core" }, g);
    var text = "";
    var out = {};
    Object.defineProperty(out, "nodeValue", {
      get: function () {
        return text;
      },
      set: function (s) {
        text = s;
        var made = strokes(font, s);
        glow.setAttribute("d", made.d);
        core.setAttribute("d", made.d);
        place(made.width);
      },
    });
    return out;
  }

  /* A figure inside a dial or ring drawing: centred on (`cx`, `cy`), `high` units tall, smaller
   * when `chars` characters would not fit `wide`. `node` takes the hot / caution class. */
  function figure(parent, font, cx, cy, high, wide, chars) {
    var scale = Math.min(high / 70, wide / digitsWidth(font, Math.max(1, chars)));
    var node = svg("g", { class: "vf dv" }, parent);
    var inner = svg("g", {}, node);
    var out = writer(inner, font, function (width) {
      var x = cx - (width * scale) / 2;
      var y = cy - 35 * scale;
      inner.setAttribute(
        "transform",
        "translate(" + x.toFixed(1) + " " + y.toFixed(1) + ") scale(" + scale.toFixed(3) + ")",
      );
    });
    out.node = node;
    return out;
  }

  /* A figure of its own in an HTML box, as wide as `chars` characters (or as what it reads, when
   * longer). `ratio` is its width over its height and `setHeight(px)` sizes it. With `lines` the
   * monitor's scanlines are part of the drawing, three screen pixels apart. */
  function boxFigure(font, chars, lines) {
    var node = svg("svg", { class: "vf" });
    var inner = svg("g", {}, node);
    var scan = lines ? svg("path", { class: "scan" }, node) : null;
    var reserved = digitsWidth(font, Math.max(1, chars)) + 16;
    var wide = 0;
    var high = 0;
    function size() {
      if (!high) return;
      node.style.height = high + "px";
      node.style.width = Math.floor((high * wide) / LINE) + "px";
      if (!scan) return;
      var pitch = (3 * LINE) / high;
      var d = "";
      for (var y = pitch / 2; y < LINE; y += pitch) d += "M0 " + y.toFixed(1) + "H" + wide;
      scan.setAttribute("d", d);
      scan.setAttribute("stroke-width", (pitch / 3).toFixed(2));
    }
    var out = writer(inner, font, function (width) {
      var next = Math.max(reserved, width + 16);
      inner.setAttribute("transform", "translate(" + ((next - width) / 2).toFixed(1) + " 5)");
      if (next === wide) return;
      wide = next;
      node.setAttribute("viewBox", "0 0 " + wide + " " + LINE);
      size();
    });
    out.nodeValue = "";
    out.node = node;
    out.ratio = reserved / LINE;
    out.setHeight = function (px) {
      high = px;
      size();
    };
    return out;
  }

  /* The stroke font of a theme, or null for the themes that print their figures as text. */
  function fontOf(theme) {
    return theme === "scope" ? "round" : theme === "crt" ? "angular" : null;
  }

  /* ---- the plan: where everything goes for this indicator's data -------------------------- */

  function isNum(v) {
    return typeof v === "number" && isFinite(v);
  }
  function round(v) {
    return Math.round(v * 1000) / 1000;
  }
  /* Every value `min + k*step` of the range. */
  function marks(min, max, step, cap) {
    var out = [];
    for (var k = 0; k <= cap && min + k * step <= max + step * 1e-6; k++) {
      out.push(round(min + k * step));
    }
    return out;
  }

  /* Angles (degrees, clockwise from 3 o'clock) of the labels, ticks and coloured zones of the
   * dial of indicator `e` on the face of `theme`. */
  function plan(e, theme) {
    var face = FACES[theme] || FACES.sport;
    var start = face.start;
    var sweep = face.sweep;
    function angleAt(v) {
      return start + sweep * C.frac(v, e.min, e.max);
    }
    // About six or seven labelled steps (every 20 on 0-100 and 0-110).
    var step = C.niceStep((e.max - e.min || 1) * 0.75);
    var labels = marks(e.min, e.max, step, MAX_LABELS).map(function (v) {
      return { value: v, angle: angleAt(v), hot: isNum(e.redFrom) && v >= e.redFrom };
    });
    function angles(div) {
      return marks(e.min, e.max, step / div, MAX_MINOR).map(angleAt);
    }
    var zones = [];
    function zone(cls, from, to) {
      var a = angleAt(from);
      var b = angleAt(to);
      if (b - a > 0.5) zones.push({ cls: cls, from: a, to: b });
    }
    var red = isNum(e.redFrom) ? e.redFrom : null;
    var warn = isNum(e.warnFrom) ? e.warnFrom : null;
    var end = red === null ? e.max : red;
    if (face.arcs) {
      /* Aviation: a green operating arc, then the amber one (at 70 % of the scale when the
       * indicator has a red line but no warning of its own). */
      var span = e.max - e.min;
      var amber = warn !== null ? warn : red !== null ? e.min + span * 0.7 : null;
      if (amber !== null) {
        zone("zg", e.min + span * 0.3, Math.min(amber, end));
        zone("zw", amber, end);
      }
    } else if (warn !== null) {
      zone("zw", warn, end);
    }
    if (red !== null) zone("zr", red, e.max);
    return {
      angleAt: angleAt,
      step: step,
      labels: labels,
      major: angles(2),
      minor: angles(10),
      zones: zones,
    };
  }

  /* ---- drawing helpers -------------------------------------------------------------------- */

  function ticks(angles, skip, r0, r1) {
    var d = "";
    for (var i = 0; i < angles.length; i++) {
      if (skip && skip.indexOf(angles[i]) >= 0) continue;
      var a = C.polar(200, 200, r0, angles[i]);
      var b = C.polar(200, 200, r1, angles[i]);
      d +=
        "M" +
        a[0].toFixed(1) +
        " " +
        a[1].toFixed(1) +
        "L" +
        b[0].toFixed(1) +
        " " +
        b[1].toFixed(1);
    }
    return d;
  }
  /* The warning and red arcs, `zg` / `zw` / `zr`. */
  function zoneArcs(g, p, r, width) {
    for (var i = 0; i < p.zones.length; i++) {
      var z = p.zones[i];
      path(g, z.cls, C.arcPath(r, z.from, z.to, 200, 200), width);
    }
  }
  /* The printed numbers; long ones (four digits) shrink so they do not touch each other. */
  function numbers(g, p, r, size, cls, each) {
    var long = 0;
    var i;
    for (i = 0; i < p.labels.length; i++) long = Math.max(long, String(p.labels[i].value).length);
    var px = Math.round(long > 3 ? (size * 3) / long : size);
    for (i = 0; i < p.labels.length; i++) {
      var l = p.labels[i];
      var at = C.polar(200, 200, r, l.angle);
      var t = label(g, l.hot ? cls + " red" : cls, at[0], at[1], px, String(l.value));
      if (each) each(t, at, l);
    }
  }
  /* `n` arc pieces between two angles, for gauges that light up instead of moving. */
  function segments(parent, cls, cx, cy, r, a0, a1, n, width) {
    var out = [];
    var each = (a1 - a0) / n;
    for (var i = 0; i < n; i++) {
      var d = C.arcPath(r, a0 + i * each + each * 0.1, a0 + (i + 1) * each - each * 0.1, cx, cy);
      out.push(path(parent, cls, d, width));
    }
    return out;
  }
  /* The value text: its size shrinks when the range needs more than `fits` characters. */
  function value(parent, o, size, y, fits) {
    var px = Math.round(o.chars > fits ? (size * fits) / o.chars : size);
    return label(parent, "dv", 200, y, px, "");
  }

  /* ---- the faces --------------------------------------------------------------------------- */

  /* `reach`: how far the needle's tip is from its pivot, in viewBox units. */
  var FACES = {
    sport: {
      reach: 170,
      start: 135,
      sweep: 270,
      draw: function (L, p, e, o) {
        var f = L.face;
        var rim = gradient(
          f,
          "linear",
          "rim",
          { x1: 0, y1: 0, x2: 1, y2: 1 },
          [0, 0.22, 0.48, 0.74, 1],
        );
        var dial = gradient(
          f,
          "radial",
          "dial",
          { cx: 200, cy: 200, r: 186, gradientUnits: "userSpaceOnUse" },
          [0, 0.55, 0.86, 1],
        );
        circle(f, "", 200, 200, 197, { fill: rim });
        circle(f, "well", 200, 200, 188);
        circle(f, "", 200, 200, 185, { fill: dial });
        for (var r = 190; r <= 196; r += 2) circle(f, "groove", 200, 200, r);
        zoneArcs(f, p, 175, 15);
        path(f, "tk1", ticks(p.minor, p.major, 182, 170), 2);
        path(f, "tk2", ticks(p.major, null, 182, 156), 5);
        numbers(f, p, 128, 31, "tl");
        circle(f, "inner", 200, 200, 72);
        label(f, "unit", 200, 260, 22, e.unit);
        path(L.needle, "ndl", "M152 191L200 189L370 198.6V201.4L200 211L152 209Z");
        path(L.needle, "shade", "M200 200H370V201.4L200 211L152 209V200Z");
        var hub = gradient(L.top, "radial", "hubg", { cx: 0.38, cy: 0.32, r: 0.8 }, [0, 0.45, 1]);
        circle(L.top, "hubo", 200, 200, 34, { fill: hub });
        circle(L.top, "hubi", 200, 200, 11);
        return value(L.text, o, 70, 321, 3);
      },
    },
    classic: {
      reach: 162,
      start: 135,
      sweep: 270,
      draw: function (L, p, e, o) {
        var f = L.face;
        var rim = gradient(
          f,
          "linear",
          "rim",
          { x1: 0, y1: 0, x2: 0.6, y2: 1 },
          [0, 0.3, 0.52, 0.74, 1],
        );
        var dial = gradient(
          f,
          "radial",
          "dial",
          { cx: 200, cy: 175, r: 215, gradientUnits: "userSpaceOnUse" },
          [0, 0.62, 1],
        );
        circle(f, "", 200, 200, 198, { fill: rim });
        circle(f, "well", 200, 200, 184);
        circle(f, "", 200, 200, 180, { fill: dial });
        path(f, "ring1", C.arcPath(166, 135, 405, 200, 200), 1.5);
        path(f, "ring1", C.arcPath(153, 135, 405, 200, 200), 1.5);
        zoneArcs(f, p, 159.5, 13);
        path(f, "tk1", ticks(p.minor, p.major, 166, 153), 1.6);
        path(f, "tk2", ticks(p.major, null, 172, 147), 4);
        numbers(f, p, 120, 33, "tl");
        if (o.caption && !o.mini) label(f, "cap", 200, 142, 19, o.caption);
        label(f, "unit", 200, 262, 20, e.unit);
        path(L.needle, "ndl2", "M140 200H200", 7);
        path(L.needle, "ndl", "M200 195.5L362 199.2V200.8L200 204.5Z");
        circle(L.needle, "ndl", 148, 200, 9);
        var hub = gradient(L.top, "radial", "hubg", { cx: 0.35, cy: 0.3, r: 0.8 }, [0, 0.45, 1]);
        circle(L.top, "hubo", 200, 200, 23, { fill: hub });
        return value(L.text, o, 63, 322, 3);
      },
    },
    aviation: {
      reach: 166,
      start: 135,
      sweep: 270,
      arcs: true,
      draw: function (L, p, e, o) {
        var f = L.face;
        svg("rect", { class: "plate", x: 4, y: 4, width: 392, height: 392, rx: 14 }, f);
        svg("rect", { class: "bevel", x: 8, y: 8, width: 384, height: 384, rx: 11 }, f);
        circle(f, "well", 200, 200, 188);
        circle(f, "dialf", 200, 200, 182);
        [
          [28, 28, 35],
          [372, 28, -20],
          [28, 372, 70],
          [372, 372, 10],
        ].forEach(function (s) {
          circle(f, "screw", s[0], s[1], 12);
          svg(
            "path",
            {
              class: "slot",
              d: "M" + (s[0] - 7) + " " + s[1] + "h14",
              transform: "rotate(" + s[2] + " " + s[0] + " " + s[1] + ")",
            },
            f,
          );
        });
        zoneArcs(f, p, 170, 12);
        path(f, "tk1", ticks(p.minor, p.major, 162, 148), 2.4);
        path(f, "tk2", ticks(p.major, null, 176, 138), 6);
        numbers(f, p, 112, 37, "tl", function (t, at, l) {
          // The slit would cut four-digit numbers apart.
          if (String(l.value).length > 3) return;
          path(f, "stencil", "M" + (at[0] - 30) + " " + at[1].toFixed(1) + "h60", 2.2);
        });
        if (o.caption && !o.mini) label(f, "cap", 200, 140, 22, o.captionShort);
        label(f, "unit", 200, 262, 21, e.unit);
        path(L.needle, "tail", "M140 194H200V193H284V207H200V206H140Z");
        path(L.needle, "ndl", "M282 192L344 194.5L366 200L344 205.5L282 208Z");
        svg("rect", { class: "tail", x: 132, y: 190, width: 24, height: 20, rx: 3 }, L.needle);
        circle(L.top, "hubo", 200, 200, 22);
        circle(L.top, "hubi", 200, 200, 7);
        svg("rect", { class: "win", x: 139, y: 299, width: 122, height: 66, rx: 4 }, L.top);
        return value(L.text, o, 60, 333, 3);
      },
    },
    hifi: {
      reach: 227,
      start: 232,
      sweep: 76,
      /* A backlit VU window; the needle pivots below it and the value sits underneath. */
      viewBox: "0 0 344 232",
      aspect: 344 / 232,
      origin: "50% " + ((268 / 232) * 100).toFixed(2) + "%",
      outside: true,
      draw: function (L, p, e, o) {
        var f = L.face;
        var cx = 172;
        var cy = 268;
        var glow = gradient(
          f,
          "radial",
          "dial",
          { cx: cx, cy: 232, r: 262, gradientUnits: "userSpaceOnUse" },
          [0, 0.45, 0.8, 1],
        );
        svg("rect", { width: 344, height: 232, fill: glow }, f);
        var i;
        function marksPath(list, skip, r1) {
          var d = "";
          for (var k = 0; k < list.length; k++) {
            if (skip && skip.indexOf(list[k]) >= 0) continue;
            var a = C.polar(cx, cy, 214, list[k]);
            var b = C.polar(cx, cy, r1, list[k]);
            d +=
              "M" +
              a[0].toFixed(1) +
              " " +
              a[1].toFixed(1) +
              "L" +
              b[0].toFixed(1) +
              " " +
              b[1].toFixed(1);
          }
          return d;
        }
        var half = [];
        for (i = 0; i < p.minor.length; i += 2) half.push(p.minor[i]);
        var big = p.labels.map(function (l) {
          return l.angle;
        });
        path(f, "ring1", C.arcPath(214, p.angleAt(e.min), p.angleAt(e.max), cx, cy), 2.5);
        for (i = 0; i < p.zones.length; i++) {
          var z = p.zones[i];
          path(f, z.cls, C.arcPath(206, z.from, z.to, cx, cy), 14);
        }
        path(f, "tk1", marksPath(half, big, 224), 1.5);
        path(f, "tk2", marksPath(big, null, 232), 3.5);
        for (i = 0; i < p.labels.length; i++) {
          var l = p.labels[i];
          var at = C.polar(cx, cy, 248, l.angle);
          var size = String(l.value).length > 3 ? 14 : 19;
          var t = label(f, l.hot ? "tl red" : "tl", at[0], at[1], size, String(l.value));
          t.setAttribute(
            "transform",
            "rotate(" +
              (l.angle - 270).toFixed(1) +
              " " +
              at[0].toFixed(1) +
              " " +
              at[1].toFixed(1) +
              ")",
          );
        }
        label(f, "unit", cx, 128, e.unit.length > 3 ? 26 : 34, e.unit);
        if (o.caption) label(f, "cap", cx, 164, 12, o.caption);
        path(L.needle, "ndl", "M172 266.5H399V269.5H172Z");
        path(L.top, "hubo", "M92 232Q172 172 252 232Z");
        return null;
      },
    },
    racing: {
      reach: 192,
      start: 135,
      sweep: 270,
      /* No bezel and no needle shaft: a segmented band, a wedge on it and a huge figure. */
      viewBox: "-30 -30 460 460",
      strip: true,
      draw: function (L, p, e, o) {
        var f = L.face;
        var seg = 270 / RACING_SEGMENTS;
        for (var i = 0; i < RACING_SEGMENTS; i++) {
          var a = 135 + i * seg;
          var cls = "seg";
          for (var z = 0; z < p.zones.length; z++) {
            var at = p.zones[z];
            if (a + seg / 2 >= at.from && a + seg / 2 <= at.to) cls = "seg " + at.cls;
          }
          path(f, cls, C.arcPath(169, a + 0.9, a + seg - 0.9, 200, 200), 34);
        }
        numbers(f, p, 207, 22, "tl");
        path(L.needle, "ndl", "M338 187L392 194V206L338 213Z");
        label(f, "unit", 200, 307, 30, o.caption ? e.unit + " " + o.captionShort : e.unit);
        return value(L.text, o, 178, 204, 2.4);
      },
    },
  };
  FACES.classicDay = FACES.classic;

  /* Oscilloscope: a round tube with its graticule; the reading is a beam with its afterglow that
   * turns around the scale, with the figure and a minute of history in the middle. The glass is
   * painted under the beam, so nothing static is blended over what moves. */
  FACES.scope = {
    reach: 182,
    start: 135,
    sweep: 270,
    trace: { x: 140, y: 262, w: 120, h: 34 },
    draw: function (L, p, e, o) {
      var f = L.face;
      var rim = gradient(f, "linear", "rim", { x1: 0, y1: 0, x2: 1, y2: 1 }, [0, 0.35, 0.7, 1]);
      var tube = gradient(
        f,
        "radial",
        "dial",
        { cx: 200, cy: 190, r: 205, gradientUnits: "userSpaceOnUse" },
        [0, 0.7, 1],
      );
      circle(f, "", 200, 200, 198, { fill: rim });
      circle(f, "well", 200, 200, 191);
      circle(f, "", 200, 200, 187, { fill: tube });
      var grid = "";
      for (var i = -4; i <= 4; i++) {
        var half = Math.sqrt(182 * 182 - 40 * i * (40 * i));
        var at = 200 + i * 40;
        grid += "M" + at + " " + (200 - half).toFixed(1) + "V" + (200 + half).toFixed(1);
        grid += "M" + (200 - half).toFixed(1) + " " + at + "H" + (200 + half).toFixed(1);
      }
      path(f, "grat", grid, 1);
      circle(f, "", 200, 200, 92, { fill: tube });
      path(f, "gloss", "M62 92Q200 -40 338 92Q200 40 62 92Z");
      zoneArcs(f, p, 182, 8);
      path(f, "tk1", ticks(p.minor, p.major, 177, 167), 2);
      path(f, "tk2", ticks(p.major, null, 177, 157), 4);
      numbers(f, p, 135, 29, "tl");
      label(f, "unit", 200, 247, 23, e.unit);
      path(f, "base", "M140 297H260", 1);
      /* The beam points at 3 o'clock; the builder turns its layer. The afterglow trails it. */
      for (var k = 0; k < 10; k++) {
        var a1 = -k * 4.5;
        var a0 = a1 - 4.6;
        var o0 = C.polar(200, 200, 180, a0);
        var o1 = C.polar(200, 200, 180, a1);
        var i0 = C.polar(200, 200, 96, a0);
        var i1 = C.polar(200, 200, 96, a1);
        var d =
          "M" + i0 + "L" + o0 + "A180 180 0 0 1 " + o1 + "L" + i1 + "A96 96 0 0 0 " + i0 + "Z";
        var fade = 0.3 * Math.pow(1 - k / 10, 1.8);
        svg("path", { class: "wake", d: d, "fill-opacity": fade.toFixed(3) }, L.needle);
      }
      path(L.needle, "halo", "M298 200H376", 18);
      path(L.needle, "ray", "M298 200H376", 6);
      circle(L.needle, "wake", 376, 200, 13, { "fill-opacity": 0.35 });
      circle(L.needle, "tip", 376, 200, 6);
      return figure(L.text, "round", 200, 191, 74, 168, o.chars);
    },
  };

  /* Tube monitor: a ring of segments that light up in the colour of their zone, a vector arrow
   * gliding inside it and the figure in the middle of a wireframe web. */
  FACES.crt = {
    reach: 134,
    start: 135,
    sweep: 270,
    segments: CRT_SEGMENTS,
    draw: function (L, p, e, o) {
      var f = L.face;
      function web(radius) {
        var d = "";
        for (var k = 0; k <= 12; k++) {
          d += (k ? "L" : "M") + C.polar(200, 200, radius, 15 + k * 30);
        }
        return d;
      }
      var spokes = "";
      for (var n = 0; n < 12; n++) {
        spokes +=
          "M" + C.polar(200, 200, 104, 15 + n * 30) + "L" + C.polar(200, 200, 132, 15 + n * 30);
      }
      path(f, "web", web(132) + web(104) + spokes, 1.5);
      var seg = 270 / CRT_SEGMENTS;
      var lit = [];
      for (var i = 0; i < CRT_SEGMENTS; i++) {
        var a = 135 + i * seg;
        var zone = "";
        for (var z = 0; z < p.zones.length; z++) {
          var at = p.zones[z];
          if (a + seg / 2 >= at.from && a + seg / 2 <= at.to) zone = " " + at.cls;
        }
        var d = C.arcPath(156, a + 1.3, a + seg - 1.3, 200, 200);
        path(f, "off" + zone, d, 30);
        lit.push(path(L.top, "lit" + zone, d, 30));
      }
      numbers(f, p, 186, 21, "tl");
      label(f, "unit", 200, 262, 26, e.unit);
      path(L.needle, "halo", "M334 200L309 187L315 200L309 213Z", 10);
      path(L.needle, "arrow", "M334 200L309 187L315 200L309 213Z", 3);
      L.lit = lit;
      var value = figure(L.text, "angular", 200, 204, 68, 164, o.chars);
      var rows = "";
      for (var y = 14; y < 400; y += 6) rows += "M14 " + y + "H386";
      path(L.top, "scan", rows, 1.6);
      return value;
    },
  };

  root.SDFaces = {
    THEMES: THEMES,
    themeName: themeName,
    /* The face of a theme, or null for the theme that keeps the original dial. */
    face: function (theme) {
      return FACES[theme] || null;
    },
    fontOf: fontOf,
    figure: figure,
    boxFigure: boxFigure,
    strokes: strokes,
    plan: plan,
    segments: segments,
    svg: svg,
  };
})(typeof window !== "undefined" ? window : this);
