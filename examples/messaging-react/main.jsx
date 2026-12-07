import React, { useState } from "react";
import { createRoot } from "react-dom/client";
import { connect } from "@sleepapi/client";
import { createWelcomeEmailWorker } from "../messaging-js/worker.mjs";
import { welcomeRetrySequence } from "../messaging-js/welcome-scenario.mjs";
import "./style.css";

const api = connect(new URL("/sleepapi", window.location.origin));

function CapturedAttempts({ attempts }) {
  return (
    <section aria-labelledby="captures">
      <h2 id="captures">Captured emails</h2>
      {attempts.length === 0 ? <p>Run a send to inspect the submitted emails.</p> : (
        <ol>
          {attempts.map(({ attempt, status, message }) => (
            <li key={attempt}>
              <div className="attempt-header">
                <strong>Attempt {attempt}</strong>
                <span>HTTP {status}</span>
              </div>
              <dl>
                <dt>To</dt><dd>{message.to}</dd>
                <dt>Subject</dt><dd>{message.subject}</dd>
                <dt>Text</dt><dd>{message.text}</dd>
              </dl>
            </li>
          ))}
        </ol>
      )}
    </section>
  );
}

function App() {
  const [name, setName] = useState("Ada");
  const [email, setEmail] = useState("ada@example.test");
  const [pending, setPending] = useState(false);
  const [status, setStatus] = useState("");
  const [attempts, setAttempts] = useState([]);

  async function sendWelcome(event) {
    event.preventDefault();
    if (pending) return;
    setPending(true);
    setAttempts([]);
    setStatus("Submitting the welcome email…");
    try {
      const result = await api.withRun({ email: welcomeRetrySequence() }, async run => {
        const worker = createWelcomeEmailWorker({
          sendEmail: async message => {
            const response = await run.sendEmail(message);
            if (response.status === 429) {
              setStatus(`HTTP 429 received. Retrying after ${response.headers.get("retry-after")} second.`);
            }
            return response;
          },
        });
        const outcome = await worker.process({ name, email });
        return { outcome, attempts: await run.emailAttempts() };
      });
      setAttempts(result.attempts);
      if (result.outcome.state === "accepted") {
        setStatus(`Accepted · HTTP 202 · ${result.outcome.id}`);
      } else if (result.outcome.state === "rejected") {
        setStatus(`Rejected · HTTP ${result.outcome.status}`);
      } else {
        setStatus("The worker lost the reply and deferred reconciliation.");
      }
    } catch (error) {
      setStatus(`Simulation failed. Check that SleepAPI is running. ${error.message}`);
    } finally {
      setPending(false);
    }
  }

  return (
    <>
      <header><b>SleepAPI</b> / React example</header>
      <main>
        <h1>Welcome email retry</h1>
        <p className="intro">SleepAPI rate-limits the first send. The worker waits one second and retries the same email.</p>
        <div className="panels">
          <section aria-labelledby="recipient">
            <h2 id="recipient">Recipient</h2>
            <form onSubmit={sendWelcome}>
              <label>Name<input value={name} onChange={event => setName(event.target.value)} required disabled={pending} /></label>
              <label>Email address<input type="email" value={email} onChange={event => setEmail(event.target.value)} required disabled={pending} /></label>
              <button type="submit" disabled={pending}>{pending ? "Sending…" : "Send welcome email"}</button>
              <p role="status">{status}</p>
            </form>
          </section>
          <CapturedAttempts attempts={attempts} />
        </div>
      </main>
    </>
  );
}

createRoot(document.getElementById("root")).render(<App />);
