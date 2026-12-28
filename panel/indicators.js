/* SideDeck panel indicators: draws the display-only sensor widgets of a page.
 * Each style builds its static face once (DOM and SVG, no filters, shadows or gradients); a tick
 * only moves transforms and dash offsets (CSS transitions do the animation), toggles classes and
 * writes text when the shown string changed. An indicator holds no action and sends nothing.
 * Conservative syntax on purpose: it runs on old Android WebViews. */
(function (root) {
  "use strict";

  var C = root.SDCore;
  var F = root.SDFaces;
  var svg = F.svg;
  var COLOR_RE = /^#(?:[0-9a-fA-F]{3}|[0-9a-fA-F]{6})$/;
  var LEDS = 12;
  var GRAPH_POINTS = 60;
  var MAX_CORES = 64;
  var MAX_TICKS = 40; // a dial never draws more tick marks than this, whatever its range
  var RING_SEGMENTS = 30; // themed rings light up in steps instead of sliding
  var SHIFT_LIGHTS = 16;

  var S = C.STRINGS.en;
  function now() {
    return root.performance.now();
  }
  // Small changes of needles, bars and numbers are written in a few steps (see core.js).
  var stepper = C.makeStepper(
    C.SETTINGS,
    function (f, ms) {
      return root.setTimeout(f, ms);
    },
    function (id) {
      root.clearTimeout(id);
    },
    now,
  );
  var counters = C.makeCounters(
    C.SETTINGS,
    function (f) {
      return root.requestAnimationFrame(f);
    },
    now,
    stepper,
  );

  /* ---- tiny DOM helpers --------------------------------------------------------------------- */

  function html(tag, cls, parent) {
    var e = document.createElement(tag);
    if (cls) e.className = cls;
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
  /* The box of a node in device pixels, for the smallest movement worth drawing. Zero while it is
   * not on screen. */
  function pixels(node, dpr) {
    var r = node.getBoundingClientRect();
    return { w: r.width * dpr, h: r.height * dpr, side: Math.min(r.width, r.height) * dpr };
  }
  /* The pixels between two values when `step` is one of them; unknown counts as very many. */
  function unitsOf(from, to, step) {
    return from !== null && step > 0 ? Math.abs(to - from) / step : Infinity;
  }
  /* Takes the style `prop` of `node` to `to`, `units` device pixels away; `css` writes a value.
   * A long way is left to the CSS transition; a short one is written pixel by pixel, so that no
   * frame is drawn in between. `node._v` is what the node was last told to show. */
  function glide(node, prop, css, to, units) {
    var from = node._v;
    var n = typeof from === "number" ? C.stepsFor(C.SETTINGS, units) : 0;
    if (!n) {
      stepper.stop(node);
      node._v = to;
      if (node._held) {
        node._held = false;
        node.style.transition = "";
      }
      node.style[prop] = css(to);
      return;
    }
    if (!node._held) {
      node._held = true;
      node.style.transition = "none";
    }
    stepper.move(node, n, function (p) {
      node._v = from + (to - from) * p;
      node.style[prop] = css(node._v);
    });
  }
  function rotate(deg) {
    return "rotate(" + deg.toFixed(1) + "deg)";
  }
  function scaleY(share) {
    return "scaleY(" + share.toFixed(3) + ")";
  }
  function dashOffset(share) {
    return (100 - share * 100).toFixed(1);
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

  /* Fills a bar track to `share` (0..1). The oscilloscope slides the fill in, so that the bright
   * edge of its beam keeps its thickness; every other theme stretches it. */
  function fillTo(fill, look, vertical, share, units) {
    glide(
      fill,
      "transform",
      function (s) {
        if (look !== "scope") return (vertical ? "scaleY(" : "scaleX(") + s.toFixed(3) + ")";
        var rest = ((1 - s) * 100).toFixed(1);
        return vertical ? "translateY(" + rest + "%)" : "translateX(-" + rest + "%)";
      },
      share,
      units,
    );
  }

  /* A minute of history of one sensor on a strip `w` x `h`, scaled to its own recent values (at
   * least a tenth of the indicator's range, so noise does not read as a mountain). `push` keeps it
   * growing off screen; `draw` rewrites the path only when it changed. */
  function history(e, line, w, h) {
    var buf = [];
    var last = "";
    return {
      buf: buf,
      push: function (ctx) {
        buf.push(ctx.v[e.sensor]);
        if (buf.length > GRAPH_POINTS) buf.shift();
      },
      draw: function () {
        var lo = Infinity;
        var hi = -Infinity;
        for (var i = 0; i < buf.length; i++) {
          if (typeof buf[i] !== "number") continue;
          if (buf[i] < lo) lo = buf[i];
          if (buf[i] > hi) hi = buf[i];
        }
        var d = "";
        if (lo <= hi) {
          var room = Math.max(hi - lo, (e.max - e.min) / 10);
          var mid = (lo + hi) / 2;
          d = C.sparkPath(buf, mid - room / 2, mid + room / 2, w, h);
        }
        if (d === last) return;
        last = d;
        line.setAttribute("d", d);
      },
    };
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
    nd._v = C.needleAngle(0);
    svg("polygon", { points: "90,95.1 " + (100 + r - 12) + ",100 90,104.9" }, nd);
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
    // What the needle and the load show, and the smallest change of each worth animating.
    var lastAngle = C.needleAngle(0);
    var lastLoad = null; // null: the first value is drawn exactly
    var angleStep = 0;
    var loadStep = 0;

    return {
      node: node,
      calibrate: function (dpr) {
        var unit = pixels(dial, dpr).side / 200; // device px per viewBox unit
        angleStep = C.turnStep((r - 12) * unit);
        if (mode === "bar") loadStep = C.lengthStep(pixels(sideFill.parentNode, dpr).h);
        else if (mode !== "") {
          var radius = mode === "arc" ? 97 : 17;
          loadStep = C.lengthStep((radius * unit * 270 * Math.PI) / 180);
        }
      },
      update: function (ctx) {
        var v = ctx.v[e.sensor];
        var angle = C.follow(lastAngle, C.needleAngle(C.frac(v, e.min, e.max)), angleStep);
        if (angle !== lastAngle) {
          glide(nd, "transform", rotate, angle, unitsOf(lastAngle, angle, angleStep));
          lastAngle = angle;
        }
        counters.set(valueCounter, v, undefined, ctx.snap);
        setZone(vt, "vt", C.zoneOf(v, warnAt, redAt));
        if (head.sub) setText(head.sub, textOf(ctx, e.subtitle));
        if (!loadId) return;
        var load = ctx.v[loadId];
        var lf = C.follow(lastLoad, C.frac(load, 0, 100), loadStep);
        if (lf !== lastLoad) {
          var px = unitsOf(lastLoad, lf, loadStep);
          lastLoad = lf;
          if (sideFill) glide(sideFill, "transform", scaleY, lf, px);
          if (arcFill) glide(arcFill, "strokeDashoffset", dashOffset, lf, px);
          if (miniFill) glide(miniFill, "strokeDashoffset", dashOffset, lf, px);
        }
        if (sideCounter) counters.set(sideCounter, load, undefined, ctx.snap);
        if (miniCounter) counters.set(miniCounter, load, undefined, ctx.snap);
      },
    };
  }

  /* Lights the first `n` of a list of nodes; writes only when `n` changed. `base(i)` is the
   * class of node `i` when it is off. */
  function lighter(list, base) {
    var lit = -1;
    return function (n) {
      if (n === lit) return;
      lit = n;
      for (var i = 0; i < list.length; i++) {
        var cls = base ? base(i) : (list[i].getAttribute("class") || "").replace(/ ?\bon$/, "");
        list[i].setAttribute("class", i < n ? (cls + " on").replace(/^ /, "") : cls);
      }
    };
  }

  /* ---- themed needle: stacked layers so a tick only rotates one of them ----------------------- */

  /* The same data as `buildNeedle`, drawn with the face of the theme (faces.js): the face is
   * painted once, the needle is a layer of its own that only rotates, and the value text sits
   * in a third one. The load is a side bar, shift lights, or lit segments on the dial. */
  function buildDial(e, node, theme) {
    var face = F.face(theme);
    var mode = e.load ? e.load.mode : "";
    var loadId = e.load ? e.load.sensor : "";
    var strip = mode === "bar" && face.strip === true;
    var side = mode !== "" && !strip && (mode === "bar" || face.outside === true);
    var head = header(node, e, true);
    var lights = [];
    var stripCounter = null;
    if (strip) {
      var top = html("div", "strip", node);
      var row = html("div", "shift", top);
      for (var i = 0; i < SHIFT_LIGHTS; i++) {
        lights.push(html("i", i >= 13 ? "rd" : i >= 9 ? "am" : "", row));
      }
      var pct = html("span", "loadp", top);
      var figure = html("span", "", pct);
      stripCounter = liveValue(figure, "", e, loadId, "", "");
      textNode(html("small", "", figure), " %");
      textNode(html("span", "lb0", pct), S.load);
    }
    var body = html("div", "gbody", node);
    var column = html("div", "dcol", body);
    var box = html("div", "dlbox", column);
    var stage = html("div", "dl", box);
    var viewBox = face.viewBox || "0 0 400 400";
    function layer(cls, parent) {
      return svg("svg", { class: cls, viewBox: viewBox }, parent);
    }
    var faceSvg = layer("fc", stage);
    var turn = html("div", "ndw", stage);
    if (face.origin) turn.style.transformOrigin = face.origin;
    var needleSvg = layer("nl", turn);
    var topSvg = layer("tp", stage);
    var parts = { face: faceSvg, needle: needleSvg, top: topSvg, text: topSvg };
    // Segments around the dial need it drawn a little smaller.
    var arcLoad = mode === "arc" && !side;
    if (arcLoad) {
      var shrink = "translate(200 200) scale(0.87) translate(-200 -200)";
      parts.face = svg("g", { transform: shrink }, faceSvg);
      parts.needle = svg("g", { transform: shrink }, needleSvg);
      parts.top = parts.text = svg("g", { transform: shrink }, topSvg);
    }
    var plan = F.plan(e, theme);
    var celsius = e.unit === "\u00b0C";
    var value = face.draw(parts, plan, e, {
      chars: C.widestChars(e.min, e.max, dec(e.sensor)),
      caption: celsius ? S.dialTemp : "",
      captionShort: celsius ? S.dialTempShort : "",
      mini: mode === "mini" && !side,
    });
    var outside = null;
    if (!value) {
      outside = html("div", "dout", column);
      value = html("span", "dvh", outside);
    }
    // A tube theme's face hands back a stroke figure instead of a node to write text into.
    var stroke = value.node ? value : null;
    var valueNode = stroke ? stroke.node : value;
    var valueCounter = counters.create(stroke || textNode(value, ""), dec(e.sensor), "", "");
    var valueBase = stroke ? "vf dv" : outside ? "dvh" : "dv";
    if (outside) textNode(html("small", "", outside), e.unit);

    var segments = parts.lit ? lighter(parts.lit) : null;
    var trace = null;
    if (face.trace) {
      var at = face.trace;
      var line = svg("path", { class: "ln", transform: "translate(" + at.x + " " + at.y + ")" });
      parts.top.appendChild(line);
      trace = history(e, line, at.w, at.h);
    }

    var lightLoad = null;
    var lightCount = 0;
    var miniCounter = null;
    if (arcLoad) {
      var far = face.viewBox ? 220 : 191;
      var width = face.viewBox ? 14 : 11;
      var arc = F.segments(topSvg, "lseg", 200, 200, far, 135, 405, 24, width);
      lightCount = arc.length;
      lightLoad = lighter(arc);
    } else if (mode === "mini" && !side) {
      var y = face.strip ? 362 : 134;
      var small = F.segments(topSvg, "lseg", 200, y, 30, 135, 405, 12, 9);
      lightCount = small.length;
      lightLoad = lighter(small);
      var text = svg("text", { class: "mt", x: 200, y: y, "font-size": 21 }, topSvg);
      miniCounter = counters.create(textNode(text, ""), 0, "", "%");
    } else if (strip) {
      lightCount = lights.length;
      lightLoad = lighter(lights);
    }

    var sideFill = null;
    var sideCounter = null;
    if (side) {
      var col = html("div", "side", body);
      textNode(html("span", "lb0", col), S.load);
      var track = html("div", "vb", col);
      sideFill = html("i", "", track);
      sideCounter = liveValue(col, "sv", e, loadId, "", "%");
    }

    var lastAngle = plan.angleAt(e.min);
    var lastScale = null;
    var angleStep = 0;
    var loadStep = 0;
    turn.style.transform = "rotate(" + lastAngle.toFixed(1) + "deg)";
    turn._v = lastAngle;

    return {
      node: node,
      group: "",
      push: trace ? trace.push : undefined,
      samples: trace ? trace.buf : undefined,
      /* Sizes the dial to its box: the needle turns about a point of its own layer. */
      measure: function () {
        return 0;
      },
      setFont: function () {
        if (outside) {
          outside.style.fontSize = C.clamp(Math.floor(node.clientHeight * 0.14), 12, 58) + "px";
        }
        // A square face is centred by its own viewBox; only another shape needs sizing in
        // pixels, so that the needle's pivot stays where the face expects it.
        if (!face.aspect) return;
        var w = box.clientWidth;
        var h = box.clientHeight;
        if (!(w > 0) || !(h > 0)) return;
        var wide = Math.floor(Math.min(w, h * face.aspect));
        var high = Math.floor(wide / face.aspect);
        stage.style.width = wide + "px";
        stage.style.height = high + "px";
        stage.style.left = Math.floor((w - wide) / 2) + "px";
        stage.style.top = Math.floor((h - high) / 2) + "px";
      },
      calibrate: function (dpr) {
        var width = Number(viewBox.split(" ")[2]);
        angleStep = C.turnStep((face.reach * pixels(stage, dpr).side) / width);
        if (sideFill) loadStep = C.lengthStep(pixels(sideFill.parentNode, dpr).h);
      },
      update: function (ctx) {
        var v = ctx.v[e.sensor];
        var target = plan.angleAt(typeof v === "number" ? v : e.min);
        var angle = C.follow(lastAngle, target, angleStep);
        if (angle !== lastAngle) {
          glide(turn, "transform", rotate, angle, unitsOf(lastAngle, angle, angleStep));
          lastAngle = angle;
        }
        counters.set(valueCounter, v, undefined, ctx.snap);
        setZone(valueNode, valueBase, C.zoneOf(v, e.warnFrom, e.redFrom));
        if (head.sub) setText(head.sub, textOf(ctx, e.subtitle));
        if (segments) segments(C.ledsLit(C.frac(v, e.min, e.max), parts.lit.length));
        if (trace) trace.draw();
        if (!loadId) return;
        var load = ctx.v[loadId];
        var lf = C.frac(load, 0, 100);
        if (lightLoad) lightLoad(C.ledsLit(lf, lightCount));
        var scale = sideFill ? C.follow(lastScale, lf, loadStep) : lastScale;
        if (scale !== lastScale) {
          fillTo(sideFill, theme, true, scale, unitsOf(lastScale, scale, loadStep));
          lastScale = scale;
        }
        if (sideCounter) counters.set(sideCounter, load, undefined, ctx.snap);
        if (stripCounter) counters.set(stripCounter, load, undefined, ctx.snap);
        if (miniCounter) counters.set(miniCounter, load, undefined, ctx.snap);
      },
    };
  }

  /* ---- ring: a closed arc with the value inside ---------------------------------------------- */

  /* Dark slides a dash along the arc; the other themes light up segments. */
  function buildRing(e, node, theme) {
    header(node, e, false);
    var box = html("div", "ringb", node);
    var d = C.arcPath(48, 135, 405, 60, 60);
    var face = svg("svg", { viewBox: "0 0 120 120" }, box);
    var segs = null;
    var light = null;
    var fill = null;
    var lastZone = null;
    if (theme === "dark") {
      svg("path", { class: "trk", d: d }, face);
      fill = svg("path", { class: "fl", d: d, pathLength: "100" }, face);
    } else {
      svg("circle", { class: "plate", cx: 60, cy: 60, r: 39 }, face);
      segs = F.segments(face, "sg", 60, 60, 48, 135, 405, RING_SEGMENTS, 10);
    }
    var font = F.fontOf(theme);
    var target;
    if (font) {
      var chars = C.widestChars(e.min, e.max, dec(e.sensor));
      target = F.figure(face, font, 60, 58, 26, 58, chars);
      textNode(svg("text", { class: "vu", x: "60", y: "86" }, face), e.unit);
    } else {
      var vt = svg("text", { class: "vt", x: "60", y: "68" }, face);
      target = textNode(svg("tspan", {}, vt), "");
      textNode(svg("tspan", { class: "u", dx: "3" }, vt), e.unit);
    }
    var counter = counters.create(target, dec(e.sensor), "", "");
    var lastFigure = "";
    var lastShare = null;
    var shareStep = 0;
    return {
      node: node,
      calibrate: function (dpr) {
        var unit = pixels(face, dpr).side / 120; // the arc has radius 48 and sweeps 270 degrees
        shareStep = C.lengthStep((48 * unit * 270 * Math.PI) / 180);
      },
      update: function (ctx) {
        var v = ctx.v[e.sensor];
        var f = C.frac(v, e.min, maxOf(e, ctx));
        counters.set(counter, v, undefined, ctx.snap);
        var zone = C.zoneOf(v, e.warnFrom, e.redFrom);
        if (font && zone !== lastFigure) {
          lastFigure = zone;
          target.node.setAttribute("class", ("vf dv " + zone).replace(/ $/, ""));
        }
        if (segs) {
          if (zone !== lastZone) {
            lastZone = zone;
            light = lighter(segs, function () {
              return zone ? "sg " + zone : "sg";
            });
          }
          light(C.ledsLit(f, RING_SEGMENTS));
          return;
        }
        var share = C.follow(lastShare, f, shareStep);
        if (share !== lastShare) {
          var px = unitsOf(lastShare, share, shareStep);
          glide(fill, "strokeDashoffset", dashOffset, share, px);
          lastShare = share;
        }
        setZone(fill, "fl", zone);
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

  function buildNumber(e, node, compact, theme) {
    node.className += " num" + (compact ? " tx" : "");
    textNode(html("span", "lb0", node), e.label);
    var sub = e.subtitle ? textNode(html("span", "nsub", node), "") : null;
    var box = html("div", "nr", node);
    var nv = html("span", "nv", box);
    var chars = C.widestChars(e.min, e.max, dec(e.sensor));
    var font = F.fontOf(theme);
    var stroke = font ? F.boxFigure(font, chars, theme === "crt") : null;
    if (stroke) nv.appendChild(stroke.node);
    else nv.style.minWidth = chars + "ch";
    var counter = counters.create(stroke || textNode(nv, ""), dec(e.sensor), "", "");
    // The instrument themes do not print a unit that only repeats the label ("FPS" / "FPS").
    var shown = theme === "dark" || e.unit !== e.label;
    var nu = e.unit && shown ? html("span", "nu", box) : null;
    if (nu) textNode(nu, e.unit);
    // A tube theme draws the recent history under a big number that has the room for it.
    var trace = null;
    if (font && !compact && e.h >= 2) {
      var strip = svg("svg", { class: "trace", viewBox: "0 0 120 40" }, node);
      strip.setAttribute("preserveAspectRatio", "none");
      var floor = "M0 22H120M0 31H120M0 39H120";
      for (var i = -6; i <= 6; i++) floor += "M" + (60 + i * 6) + " 22L" + (60 + i * 13) + " 40";
      svg("path", { class: "gd", d: floor }, strip);
      trace = history(e, svg("path", { class: "ln" }, strip), 120, 40);
    }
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
      push: trace ? trace.push : undefined,
      samples: trace ? trace.buf : undefined,
      measure: function () {
        if (stroke) {
          // A stroke figure is sized by its height; an inline unit takes its share of the width.
          var beside = compact && nu ? (e.unit || "").length * 0.19 + 0.2 : 0;
          var under = !compact && nu ? 0.72 : 1;
          var high = Math.min(box.clientHeight * under, box.clientWidth / (stroke.ratio + beside));
          return C.clamp(Math.floor(high), 10, 220);
        }
        return C.fitFont(
          box.clientWidth,
          box.clientHeight,
          chars,
          nu ? (compact ? "inline" : "below") : "",
          (e.unit || "").length,
        );
      },
      setFont: function (f) {
        if (stroke) stroke.setHeight(f);
        else nv.style.fontSize = f + "px";
        if (nu) nu.style.fontSize = Math.max(11, Math.round(f * (stroke ? 0.3 : 0.4))) + "px";
      },
      update: function (ctx) {
        var v = ctx.v[e.sensor];
        counters.set(counter, v, undefined, ctx.snap);
        if (trace) trace.draw();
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

  function buildBar(e, node, theme) {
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
    var font = F.fontOf(theme);
    var stroke = null;
    if (font) {
      // "value / total" in strokes, the unit (which may be any text) beside it.
      stroke = F.boxFigure(font, C.widestChars(e.min, e.max, dp) * 2 + 2, false);
      big.appendChild(stroke.node);
      if (e.unit) textNode(html("small", "", big), e.unit);
    }
    var counter = counters.create(stroke || textNode(big, ""), dp, "", "");
    var lastScale = null;
    var scaleStep = 0;
    var lastMax = null;
    var tail = "";
    return {
      node: node,
      calibrate: function (dpr) {
        var box = pixels(track, dpr);
        scaleStep = C.lengthStep(vertical ? box.h : box.w);
      },
      update: function (ctx) {
        var v = ctx.v[e.sensor];
        var mx = maxOf(e, ctx);
        var scale = C.follow(lastScale, C.frac(v, e.min, mx), scaleStep);
        if (scale !== lastScale) {
          fillTo(fill, theme, vertical, scale, unitsOf(lastScale, scale, scaleStep));
          lastScale = scale;
        }
        setZone(fill, "", C.zoneOf(v, e.warnFrom, e.redFrom));
        if (mx !== lastMax) {
          lastMax = mx;
          tail = " / " + C.fmt(mx, dp) + (stroke ? "" : suffix(e.unit));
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
      samples: buf,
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

  function buildCores(e, node, theme) {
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
    var gridHeight = 0; // device px, shared by the rows of bars
    function rebuild(n) {
      grid.textContent = "";
      bars = [];
      lastPct = [];
      lastZone = [];
      grid.style.gridTemplateColumns = "repeat(" + Math.ceil(n / rows) + ",minmax(0,1fr))";
      for (var i = 0; i < n; i++) {
        bars.push(html("i", "", html("div", "cb", grid)));
        lastPct.push(null);
        lastZone.push("");
      }
    }
    return {
      node: node,
      calibrate: function (dpr) {
        gridHeight = pixels(grid, dpr).h;
      },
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
          var step = 100 * C.lengthStep(gridHeight / rows);
          var pct = C.follow(lastPct[i], Math.round(C.frac(v, e.min, e.max) * 100), step);
          if (pct !== lastPct[i]) {
            fillTo(bars[i], theme, true, pct / 100, unitsOf(lastPct[i], pct, step));
            lastPct[i] = pct;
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
    leds: buildLeds,
    bar: buildBar,
    graph: buildGraph,
    cores: buildCores,
    limits: buildLimits,
  };

  function make(e, theme) {
    var look = F.themeName(theme);
    // "t" marks the widgets of the instrument themes for the rules they share.
    var node = html("div", "el " + e.style + (look === "dark" ? "" : " t"));
    if (typeof e.color === "string" && COLOR_RE.test(e.color))
      node.style.setProperty("--c", e.color);
    var row = C.SENSORS[e.sensor];
    var fixed = BUILDERS[e.style];
    // The tube themes colour by what is measured: each channel has its own phosphor.
    if (F.fontOf(look)) node.className += " " + channel(e.sensor);
    if (e.style === "number" || e.style === "text") {
      return row && row.kind === "text"
        ? buildTextValue(e, node)
        : buildNumber(e, node, e.style === "text", look);
    }
    if (e.style === "needle") {
      return F.face(look) ? buildDial(e, node, look) : buildNeedle(e, node);
    }
    if (e.style === "ring") return buildRing(e, node, look);
    if (!fixed) return { node: node, update: function () {} };
    return fixed(e, node, look);
  }

  /* Builds the widget of indicator `e` (a validated entry of a page's `indicators`). It is
   * display-only: the returned object has `node`, `update(ctx)` and sometimes `fit()`/`push(ctx)`;
   * `ctx` is `{ v: values by sensor id, max: real totals, snap: jump without rolling }`. */
  function build(e, theme) {
    var made = make(e, theme);
    // What the history of a widget belongs to, to carry it over to the next layout.
    made.key = e.id + "|" + e.sensor;
    return made;
  }

  function channel(sensor) {
    var s = String(sensor);
    if (s === "ram") return "g-ram";
    if (s === "gpu.vram") return "g-vram";
    var group = s.split(".")[0];
    return group === "cpu" || group === "fps" || group === "gpu" ? "g-" + group : "g-sys";
  }

  /* Sizes the big numbers of a list of built indicators from the boxes they sit in, and measures
   * the smallest movement each one can show. Called once per layout (and on resize), never per
   * tick. */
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
    // After the fonts: the readouts beside a bar change the room its track has.
    var dpr = root.devicePixelRatio || 1;
    for (i = 0; i < list.length; i++) if (list[i].calibrate) list[i].calibrate(dpr);
  }

  root.SDInd = {
    build: build,
    fitAll: fitAll,
    counters: counters,
    /* Power saving, asked for by the Android app: every change in steps, ten a second at most. */
    setPowerSaving: function (on) {
      C.SETTINGS.saving = on === true;
    },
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
