(() => {
  const demo = document.getElementById("demo");
  if (!demo) return;

  // Recorded by the alpha.6 worker in docs/release-evidence/2026-11-25-alpha6/lost-reply.json (evidence branch).
  const cases = {
    accept_then_drop: { run: "run-2", accepted: true, sends: 0, decision: "Suppressed duplicate" },
    connection_drop: { run: "run-1", accepted: false, sends: 1, decision: "Retried once" }
  };
  const controls = demo.querySelectorAll("[data-case]");
  const fields = demo.querySelectorAll("[data-value]");
  const status = document.getElementById("demo-status");
  const reducedMotion = window.matchMedia("(prefers-reduced-motion: reduce)");
  let selected = "accept_then_drop";
  let timer;

  function showStage(stage) {
    demo.dataset.stage = String(stage);
    if (stage < 3) timer = window.setTimeout(() => showStage(stage + 1), 460);
  }

  function select(fault, replay) {
    const record = cases[fault];
    if (!record) return;
    selected = fault;
    const values = { fault, ...record };
    for (const field of fields) {
      if (field.dataset.value in values) field.textContent = String(values[field.dataset.value]);
    }
    for (const control of controls) {
      control.setAttribute("aria-pressed", String(control.dataset.case === fault));
    }
    window.clearTimeout(timer);
    showStage(replay && !reducedMotion.matches ? 1 : 3);
    if (replay && status) {
      const summary = `Recorded ${record.run}. Client received 0 bytes. Simulated acceptance was ${record.accepted}. ` +
        `The restarted worker made ${record.sends} further ${record.sends === 1 ? "send" : "sends"} across three polls.`;
      status.replaceChildren(document.createTextNode(summary));
    }
  }

  for (const control of controls) {
    control.addEventListener("click", () => select(control.dataset.case, true));
  }
  for (const trigger of document.querySelectorAll("[data-replay]")) {
    trigger.addEventListener("click", event => {
      if (event.metaKey || event.ctrlKey || event.shiftKey || event.altKey) return;
      if (!demo.contains(trigger)) {
        event.preventDefault();
        if (!demo.hasAttribute("tabindex")) demo.tabIndex = -1;
        demo.focus({ preventScroll: true });
        const bounds = demo.getBoundingClientRect();
        if (bounds.top < 0 || bounds.bottom > window.innerHeight) {
          demo.scrollIntoView({ block: "start" });
        }
      }
      select(selected, true);
    });
  }
  select(selected, false);
})();
