(() => {
  const demo = document.getElementById("demo");
  if (!demo) return;

  // Recorded on alpha.7 by scripts/verify-lost-reply.py --installed-binary; see lost-reply.json.
  // run-2 is the receipt-checking worker, run-3 the naive worker. Both saw accept_then_drop.
  const summary = "Recorded run-2 and run-3. Both workers received 0 bytes after the provider accepted the email. " +
    "On restart, the naive worker sent again, so the provider accepted 2 emails. " +
    "The fixed worker checked the receipt and skipped, so the provider accepted 1.";
  const status = document.getElementById("demo-status");
  const reducedMotion = window.matchMedia("(prefers-reduced-motion: reduce)");
  let timer;

  function showStage(stage) {
    demo.dataset.stage = String(stage);
    if (stage < 3) timer = window.setTimeout(() => showStage(stage + 1), 520);
  }

  function replay() {
    window.clearTimeout(timer);
    showStage(reducedMotion.matches ? 3 : 1);
    if (status) status.replaceChildren(document.createTextNode(summary));
  }

  for (const trigger of document.querySelectorAll("[data-replay]")) {
    trigger.addEventListener("click", event => {
      if (event.metaKey || event.ctrlKey || event.shiftKey || event.altKey) return;
      event.preventDefault();
      demo.focus({ preventScroll: true });
      const bounds = demo.getBoundingClientRect();
      if (bounds.top < 0 || bounds.bottom > window.innerHeight) {
        demo.scrollIntoView({ block: "start" });
      }
      replay();
    });
  }
})();
