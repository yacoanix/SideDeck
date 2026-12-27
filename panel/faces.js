/* SideDeck panel dial faces: what each theme's needle gauge looks like.
 * A face is data plus one `draw` function: the shared builder in indicators.js gives it three
 * stacked SVG layers (static face, rotating needle, cap and value) and every number on the dial
 * comes from the indicator (range, warnFrom, redFrom, unit), never from a fixed 0-100 scale.
 * Colours are classes styled by themes.css; only geometry lives here. The "dark" theme has no
 * face: it keeps the original dial of indicators.js.
 * Conservative syntax on purpose: it runs on old Android WebViews. */
(function (root) {
  "use strict";

  var C = root.SDCore;
  var SVGNS = "http://www.w3.org/2000/svg";
  var THEMES = ["dark", "sport", "classic", "classicDay", "aviation", "hifi", "racing"];
  var MAX_LABELS = 24;
  var MAX_MINOR = 120;
  var RACING_SEGMENTS = 45;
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

  root.SDFaces = {
    THEMES: THEMES,
    themeName: themeName,
    /* The face of a theme, or null for the theme that keeps the original dial. */
    face: function (theme) {
      return FACES[theme] || null;
    },
    plan: plan,
    segments: segments,
    svg: svg,
  };
})(typeof window !== "undefined" ? window : this);
