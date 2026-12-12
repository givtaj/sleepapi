(() => {
  // Synthetic alpha.7 recording, scripts/verify-lost-reply.py --installed-binary.
  // Both workers saw the same missing reply. The durations are for playback.
  const byId = id => document.getElementById(id);
  const demo = byId("demo");
  const play = byId("play");
  const steps = [...demo.querySelectorAll("[data-step]")];
  const reduced = matchMedia("(prefers-reduced-motion: reduce)");
  const stages = {
    send: { worker: "Sending", provider: "Waiting", next: "accepted", ms: 1550, still: .5 },
    accepted: { worker: "Awaiting reply", provider: "Accepted", next: "lost", ms: 1400, still: .58 },
    lost: { worker: "0 bytes · no status", provider: "Accepted", next: "decision", ms: 1300 },
    decision: { worker: "0 bytes · no status", provider: "Accepted" },
    retry: { worker: "Retry · HTTP 200", provider: "Accepted twice", ms: 1150 },
    check: { worker: "Skipped retry", provider: "Accepted once", ms: 1050 }
  };
  let stage, observation, choice, playing, elapsed, last, animation;

  function draw() {
    const progress = playing ? Math.min(1, elapsed / observation.ms) : (observation.still ?? 1);
    window.drawPacket?.(stage, progress, choice);
  }

  function tick(now) {
    if (last !== undefined) elapsed += Math.min(80, now - last);
    last = now;
    if (elapsed < observation.ms) {
      if (stage !== "lost") draw();
      animation = requestAnimationFrame(tick);
    } else if (observation.next) {
      show(observation.next, true);
    } else {
      playing = false;
      demo.classList.remove("in-flight");
      draw();
    }
  }

  function updatePlayButton() {
    const active = playing && stage !== "result";
    play.classList.toggle("pause", active);
    byId("play-label").textContent = active ? "Pause demo"
      : stage === "decision" || stage === "result" ? "Replay demo"
      : elapsed || stage !== "send" ? "Resume demo" : "Play demo";
  }

  function show(next, auto = false, picked = "") {
    cancelAnimationFrame(animation);
    stage = demo.dataset.stage = next;
    choice = demo.dataset.choice = picked;
    observation = stages[choice || stage];
    elapsed = 0;
    last = undefined;
    playing = auto && stage !== "decision" && !reduced.matches;

    const result = stage === "result";
    const decision = stage === "decision";
    const { worker, provider } = observation;
    demo.classList.toggle("in-flight", result && playing);
    byId("worker-state").textContent = worker;
    byId("provider-state").textContent = provider;
    byId("category").hidden = decision || result;
    byId("headline").classList.toggle("sr-only", decision || result);
    byId("intro").hidden = decision || result;
    byId("decision").hidden = !decision;
    byId("results").hidden = !result;
    if (result) byId("verdict").textContent = choice === "retry" ? "You retried." : "You checked.";

    const position = result ? steps.length - 1 : steps.findIndex(step => step.dataset.step === stage);
    steps.forEach((step, index) => {
      if (index === position) step.setAttribute("aria-current", "step");
      else step.removeAttribute("aria-current");
      step.classList.toggle("done", index < position);
    });
    byId("demo-status").textContent = "Worker: " + worker + ". Simulated provider: " + provider + ".";

    // Keep keyboard users next to the newly revealed actions. Don't pull people
    // back to the demo if they've gone on to the local setup during playback.
    if ((decision || result) && demo.getBoundingClientRect().bottom > 0) {
      const heading = document.querySelector(result ? "#verdict" : "#decision h2");
      heading.focus({ preventScroll: true });
      if (heading.getBoundingClientRect().top < 0) demo.scrollIntoView();
    }
    updatePlayButton();
    draw();
    if (playing) animation = requestAnimationFrame(tick);
  }

  play.addEventListener("click", () => {
    if (reduced.matches) return show("decision");
    if (stage === "decision" || stage === "result") return show("send", true);
    playing = !playing;
    last = undefined;
    cancelAnimationFrame(animation);
    if (playing) animation = requestAnimationFrame(tick);
    updatePlayButton();
  });
  for (const button of steps) button.onclick = () => show(button.dataset.step);
  for (const id of ["retry", "check"]) byId(id).onclick = () => show("result", true, id);
  byId("again").onclick = () => show("decision");
  byId("reset").onclick = () => show("send");
  reduced.addEventListener("change", () => {
    if (reduced.matches && playing) show(stage === "result" ? stage : "decision", false, choice);
  });

  show("send");
  for (const node of demo.querySelectorAll(".transport [hidden]")) node.hidden = false;
  byId("fallback").hidden = true;
})();
