// The baked 3D meshes share a 1000 × 720 coordinate system with the paths.
// Only the moving packet needs per-frame updates. No GPU context is required.
(() => {
  const canvas = document.querySelector("#path");
  const ctx = canvas.getContext("2d");
  const envelope = document.querySelector(".message");
  const signal = document.querySelector("#signal");
  const { sin, cos, PI } = Math;

  function route(t, phase = 0, radius = 0) {
    // A ribbon around the send arc. Project depth into the tilted camera plane.
    const a = PI * t;
    const r = radius * sin(a);
    const twist = 2.5 * a + phase;
    const dx = r * cos(twist);
    const dz = r * sin(twist);
    return [500 - (270 + dx) * cos(a), 403 - (225 + dx) * sin(a) + dz * .48];
  }

  function glow(x, y, w, h, color) {
    ctx.save();
    ctx.translate(x, y);
    ctx.scale(w, h);
    const gradient = ctx.createRadialGradient(0, 0, 0, 0, 0, 1);
    gradient.addColorStop(0, color);
    gradient.addColorStop(1, "transparent");
    ctx.fillStyle = gradient;
    ctx.fillRect(-1, -1, 2, 2);
    ctx.restore();
  }

  function paint() {
    if (!ctx) return;
    const scale = Math.min(2, Math.max(1, canvas.clientWidth * devicePixelRatio / 1000));
    canvas.width = 1000 * scale;
    canvas.height = 720 * scale;
    ctx.scale(scale, scale);

    let seed = 41;
    const random = () => (seed = seed * 16807 % 2147483647) / 2147483647;
    // Ground reflections, machine footprints, and the return channel.
    for (const x of [230, 770]) {
      glow(x, 512, 239, 106, "#ff5f0d44");
      glow(x, 496, 158, 69, "#000");
      for (const r of [163, 178, 215]) {
        ctx.beginPath();
        ctx.ellipse(x, 494, r, r * .42, 0, 0, PI * 2);
        ctx.strokeStyle = r === 178 ? "#ff8e4d63" : "#ff8c3933";
        ctx.lineWidth = 1;
        ctx.stroke();
      }
    }
    ctx.setLineDash([5, 9]);
    ctx.strokeStyle = "#ffb98a77";
    ctx.lineWidth = 1.6;
    ctx.beginPath();
    ctx.moveTo(280, 433);
    ctx.quadraticCurveTo(500, 530, 720, 433);
    ctx.stroke();
    ctx.setLineDash([]);

    ctx.globalCompositeOperation = "lighter";
    for (let i = 0; i < 53; ++i) {
      const phase = random() * PI * 2;
      const r = i < 3 ? 0 : 7 + random() ** 2 * 91;
      ctx.beginPath();
      for (let j = 0; j <= 110; j++) ctx.lineTo(...route(j / 110, phase, r));
      ctx.lineWidth = i < 3 ? [35, 10, 2.3][i] : .35 + random();
      ctx.strokeStyle = i < 3 ? ["#ff49090d", "#ff640024", "#ffad68"][i]
        : r > 46 ? "#ff750329" : "#fe550734";
      ctx.stroke();
    }
    // Light scattered around the moving packet.
    for (let i = 0; i < 1150; i++) {
      const [x, y] = route(random(), random() * 6.28, 330 * random() ** 3);
      const size = .4 + 1.8 * random() ** 4;
      ctx.fillStyle = "rgba(255,132,57," + (.12 + random() * .65) + ")";
      ctx.beginPath();
      ctx.arc(x, y, size, 0, 2 * PI);
      ctx.fill();
      if (size > 1.7) glow(x, y, 7, 7, "#ff760855");
    }
    for (let i = 0; i <= 30; i++) {
      glow(...route(i / 30), 72, 72, "#ff5c0012");
    }
  }

  function place(node, x, y, scale = 1) {
    node.style.transform = "translate(-50%, -50%) scale(" + scale + ")";
    node.style.left = x / 10 + "%";
    node.style.top = y / 7.2 + "%";
  }

  function frame(stage, progress, choice) {
    const sending = stage === "send";
    const retry = stage === "result" && choice === "retry";
    const t = sending || retry ? progress : 1;
    const [x, y] = route(t);
    place(envelope, x, y, .21 + .79 * sin(PI * t));
    envelope.style.opacity = t === 1 ? 0 : 1;

    if (stage === "accepted") {
      // The response disappears partway back. The worker never sees a status.
      place(signal, 730 - 230 * progress, 430 + 50 * sin(progress * PI / 2));
    } else if (stage === "result" && choice === "check") {
      place(signal, 730 - 460 * progress, 430 + 50 * sin(progress * PI));
    } else {
      place(signal, 500, 480);
    }
  }

  if ("ResizeObserver" in window) new ResizeObserver(paint).observe(canvas);
  else paint();
  window.drawPacket = frame;
})();
