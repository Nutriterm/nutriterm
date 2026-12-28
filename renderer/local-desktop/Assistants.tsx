import { useEffect, useState } from "react";
import { local } from "./diary";
import { assistantGuide } from "./locations";

type Key = { id: string; name: string; write: boolean; created: string };
type Answer = { keys: Key[]; key?: string };

const access = (write: boolean) => write ? "Read and log" : "Read only";

/** Keys for AI assistants, which connect to the web host by themselves. */
export function Assistants() {
  const [keys, setKeys] = useState<Key[]>([]);
  const [made, setMade] = useState("");
  const [copied, setCopied] = useState(false);
  const [name, setName] = useState("");
  const [write, setWrite] = useState(false);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState("");
  const ask = async (method: string, ...args: unknown[]) => {
    setBusy(true);
    setError("");
    try {
      const answer = await local<Answer>(method, ...args);
      setKeys(answer.keys);
      return answer;
    } catch (failure) {
      setError(failure instanceof Error ? failure.message : "Try again.");
    } finally {
      setBusy(false);
    }
  };
  useEffect(() => { void ask("assistantKeys"); }, []);
  const create = async () => {
    const answer = await ask("assistantCreate", name, write);
    if (!answer?.key) return;
    setMade(answer.key);
    setCopied(false);
    setName("");
    setWrite(false);
  };
  const copy = async () => {
    try {
      await navigator.clipboard.writeText(made);
      setCopied(true);
    } catch {
      setError("Select the key and copy it.");
    }
  };
  return <div className="local-assistants">
    <h3>AI assistants</h3>
    <p>A cloud assistant sends what it reads to its provider. <a href={assistantGuide}
      target="_blank" rel="noreferrer noopener">Set up ↗</a></p>
    {keys.length > 0 && <dl>
      {keys.map(key => <div key={key.id}>
        <dt>{key.name} <span>{access(key.write)}</span></dt>
        <dd><button type="button" disabled={busy} aria-label={`Revoke ${key.name}`}
          onClick={() => void ask("assistantRevoke", key.id)}>Revoke</button></dd>
      </div>)}
    </dl>}
    {made ? <div className="local-assistant-key">
      <p role="status">Copy this key now. It won’t be shown again.</p>
      <span>Address <code>{location.origin}/mcp</code></span>
      <span>Key <code>{made}</code></span>
      <div>
        <button type="button" onClick={() => void copy()}>{copied ? "Copied" : "Copy key"}</button>
        <button type="button" onClick={() => setMade("")}>Done</button>
      </div>
    </div> : <form onSubmit={event => { event.preventDefault(); void create(); }}>
      <input aria-label="Assistant name" placeholder="Assistant name" value={name} maxLength={60}
        autoComplete="off" required onChange={event => setName(event.target.value)} />
      <select aria-label="Access" value={write ? "write" : "read"}
        onChange={event => setWrite(event.target.value === "write")}>
        <option value="read">{access(false)}</option>
        <option value="write">{access(true)}</option>
      </select>
      <button type="submit" disabled={busy}>Create key</button>
    </form>}
    {error && <p role="alert">{error}</p>}
  </div>;
}
