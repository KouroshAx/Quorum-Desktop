import { useEffect, useRef, useState } from "react";
import { useApp } from "../store";
import type { DialogSpec } from "../ui";
import { channelLabel, renderChatText, statusOf } from "../util";
import { Avatar } from "./Avatar";
import { Modal } from "./Modal";

type Spec<K extends DialogSpec["kind"]> = Extract<DialogSpec, { kind: K }>;

// ------------------------------------------------------------------ prompt

const BAN_DURATIONS = [
  { label: "10 minutes", minutes: 10 },
  { label: "1 hour", minutes: 60 },
  { label: "1 day", minutes: 1440 },
  { label: "1 week", minutes: 10080 },
  { label: "Permanent", minutes: 0 },
];

export function PromptDialog({ spec, onClose }: { spec: Spec<"prompt">; onClose: () => void }) {
  const [value, setValue] = useState(spec.initial ?? "");
  const [minutes, setMinutes] = useState(1440);
  return (
    <Modal title={spec.title} onClose={onClose}>
      <form className="form" onSubmit={(e) => { e.preventDefault(); spec.onSubmit(value, minutes); onClose(); }}>
        <label>
          {spec.label}
          <input autoFocus value={value} placeholder={spec.placeholder} onChange={(e) => setValue(e.target.value)} />
        </label>
        {spec.extra === "ban" && (
          <label>
            Duration
            <select value={minutes} onChange={(e) => setMinutes(Number(e.target.value))}>
              {BAN_DURATIONS.map((d) => <option key={d.minutes} value={d.minutes}>{d.label}</option>)}
            </select>
          </label>
        )}
        <div className="form-actions">
          <span className="spacer" />
          <button type="button" className="btn ghost" onClick={onClose}>Cancel</button>
          <button type="submit" className={`btn ${spec.danger ? "danger-solid" : "primary"}`}>{spec.submit}</button>
        </div>
      </form>
    </Modal>
  );
}

// ----------------------------------------------------------------- confirm

export function ConfirmDialog({ spec, onClose }: { spec: Spec<"confirm">; onClose: () => void }) {
  const [checked, setChecked] = useState(false);
  return (
    <Modal title={spec.title} onClose={onClose}>
      <div className="form">
        <p>{spec.body}</p>
        {spec.checkbox && (
          <label className="check">
            <input type="checkbox" checked={checked} onChange={(e) => setChecked(e.target.checked)} />
            {spec.checkbox}
          </label>
        )}
        <div className="form-actions">
          <span className="spacer" />
          <button className="btn ghost" onClick={onClose}>Cancel</button>
          <button className={`btn ${spec.danger ? "danger-solid" : "primary"}`} autoFocus onClick={() => { spec.onConfirm(checked); onClose(); }}>
            {spec.confirm}
          </button>
        </div>
      </div>
    </Modal>
  );
}

// ----------------------------------------------------------------- channel

export function ChannelDialog({ spec, onClose }: { spec: Spec<"channel">; onClose: () => void }) {
  const { state, actions } = useApp();
  const existing = spec.mode === "edit" ? state.snap?.channels.find((c) => c.id === spec.channelId) : undefined;

  const [name, setName] = useState(existing?.name ?? "");
  const [topic, setTopic] = useState(existing?.topic ?? "");
  const [description, setDescription] = useState(existing?.description ?? "");
  const [password, setPassword] = useState("");
  const [removePassword, setRemovePassword] = useState(false);
  const [permanent, setPermanent] = useState(true);
  const [isDefault, setIsDefault] = useState(existing?.isDefault ?? false);
  const descTouched = useRef(false);

  // The description is fetched on demand, so it may arrive after the dialog opened.
  useEffect(() => {
    if (!descTouched.current && existing?.description != null) setDescription(existing.description);
  }, [existing?.description]);

  const parentName = spec.mode === "create"
    ? spec.parent === 0 ? "the top level" : state.snap?.channels.find((c) => c.id === spec.parent)?.name ?? "a channel"
    : "";

  const submit = () => {
    if (!name.trim()) return;
    if (spec.mode === "create") {
      actions.createChannel({
        name: name.trim(), parent: spec.parent, topic: topic.trim() || undefined,
        description: description.trim() || undefined, password: password || undefined, permanent,
      });
    } else if (existing) {
      actions.editChannel({
        id: existing.id,
        name: name.trim() !== existing.name ? name.trim() : undefined,
        topic: topic !== (existing.topic ?? "") ? topic : undefined,
        description: descTouched.current ? description : undefined,
        password: removePassword ? "" : password ? password : undefined,
        isDefault: isDefault !== existing.isDefault ? isDefault : undefined,
      });
    }
    onClose();
  };

  return (
    <Modal title={spec.mode === "create" ? `Create channel in ${parentName}` : `Edit “${existing?.name ?? "channel"}”`} onClose={onClose}>
      <form className="form" onSubmit={(e) => { e.preventDefault(); submit(); }}>
        <label>
          Name
          <input autoFocus value={name} onChange={(e) => setName(e.target.value)} maxLength={40} />
        </label>
        <label>
          Topic
          <input value={topic} onChange={(e) => setTopic(e.target.value)} maxLength={255} placeholder="Shown under the server name" />
        </label>
        <label>
          Description
          <textarea className="textarea" rows={3} value={description}
            onChange={(e) => { descTouched.current = true; setDescription(e.target.value); }} placeholder="Longer text, BBCode links work" />
        </label>
        <label>
          Password
          <input type="password" value={password} disabled={removePassword}
            onChange={(e) => setPassword(e.target.value)}
            placeholder={spec.mode === "edit" ? (existing?.hasPassword ? "Leave empty to keep the current one" : "Leave empty for none") : "Optional"} />
        </label>
        {spec.mode === "edit" && existing?.hasPassword && (
          <label className="check">
            <input type="checkbox" checked={removePassword} onChange={(e) => setRemovePassword(e.target.checked)} />
            Remove the password
          </label>
        )}
        {spec.mode === "create" ? (
          <label className="check">
            <input type="checkbox" checked={permanent} onChange={(e) => setPermanent(e.target.checked)} />
            Permanent (otherwise it disappears when empty)
          </label>
        ) : (
          <label className="check">
            <input type="checkbox" checked={isDefault} onChange={(e) => setIsDefault(e.target.checked)} />
            Default channel (where new users land)
          </label>
        )}
        <div className="form-actions">
          <span className="spacer" />
          <button type="button" className="btn ghost" onClick={onClose}>Cancel</button>
          <button type="submit" className="btn primary" disabled={!name.trim()}>{spec.mode === "create" ? "Create" : "Save changes"}</button>
        </div>
      </form>
    </Modal>
  );
}

// -------------------------------------------------------------------- info

function Row({ label, children }: { label: string; children: React.ReactNode }) {
  return (
    <div className="info-row">
      <dt>{label}</dt>
      <dd>{children}</dd>
    </div>
  );
}

export function ClientInfoDialog({ clientId, onClose }: { clientId: number; onClose: () => void }) {
  const { state, actions } = useApp();
  const snap = state.snap;
  const c = snap?.clients.find((x) => x.id === clientId);
  if (!snap || !c) {
    return <Modal title="Client info" onClose={onClose}><p className="form">This user has left the server.</p></Modal>;
  }
  const channel = snap.channels.find((x) => x.id === c.channel);
  const groups = c.serverGroups.map((id) => snap.serverGroups.find((g) => g.id === id)?.name ?? `#${id}`);
  const status = statusOf(c.away);
  return (
    <Modal title="Client info" onClose={onClose}>
      <div className="info-head">
        <Avatar name={c.name} uid={c.uid} isOwn={c.id === snap.ownId} status={status} />
        <div>
          <strong>{c.name}</strong>
          <span>{status === "online" ? "Online" : status === "busy" ? "Busy" : `Away${c.away ? `: ${c.away}` : ""}`}</span>
        </div>
      </div>
      <dl className="info">
        <Row label="Channel">{channel?.name ?? "?"}</Row>
        <Row label="Server groups">{groups.length ? groups.join(", ") : "None"}</Row>
        <Row label="Talk power">{c.talkPower}{c.prioritySpeaker ? " (priority speaker)" : ""}</Row>
        <Row label="Microphone">{c.inputMuted ? "Muted" : "On"}</Row>
        <Row label="Speakers">{c.outputMuted ? "Muted" : "On"}</Row>
        {c.recording && <Row label="Recording">This user is recording</Row>}
        {c.description && <Row label="Description">{renderChatText(c.description, actions.openUrl)}</Row>}
        <Row label="Database ID">{c.dbId}</Row>
        <Row label="Unique ID"><code className="wrap">{c.uid ?? "unknown"}</code></Row>
      </dl>
    </Modal>
  );
}

export function ChannelInfoDialog({ channelId, onClose }: { channelId: number; onClose: () => void }) {
  const { state, actions } = useApp();
  const snap = state.snap;
  const ch = snap?.channels.find((x) => x.id === channelId);
  if (!snap || !ch) return <Modal title="Channel info" onClose={onClose}><p className="form">This channel no longer exists.</p></Modal>;
  const people = snap.clients.filter((c) => c.channel === ch.id);
  return (
    <Modal title={channelLabel(ch.name)} onClose={onClose}>
      <dl className="info">
        {ch.topic && <Row label="Topic">{ch.topic}</Row>}
        <Row label="Description">
          {ch.description === null ? "Loading…" : ch.description ? <span className="pre">{renderChatText(ch.description, actions.openUrl)}</span> : "No description"}
        </Row>
        <Row label="Type">{ch.permanent ? "Permanent" : "Temporary"}{ch.isDefault ? ", default channel" : ""}{ch.hasPassword ? ", password protected" : ""}</Row>
        <Row label="People">{people.length ? people.map((p) => p.name).join(", ") : "Nobody here"}</Row>
      </dl>
    </Modal>
  );
}
