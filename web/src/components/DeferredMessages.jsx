import React, { useEffect, useRef, useState } from "react";
import { LocalizedError } from "../i18n.js";
import { useLocale } from "../LocaleProvider.jsx";
import { postJson } from "../transport.js";

const endpoint = "/api/codex/messages";
const states = { waiting: "Waiting for quota", sending: "Sending", sent: "Sent", attention: "Needs review", cancelled: "Cancelled" };
const maxImageBytes = 6 * 1024 * 1024;

function readImage(file) {
  return new Promise((resolve, reject) => {
    const reader = new FileReader();
    reader.onload = () => resolve(reader.result);
    reader.onerror = () => reject(new LocalizedError("Could not read the image. Select it again."));
    reader.readAsDataURL(file);
  });
}

function ImageAttachment({ file, remove }) {
  const { t } = useLocale();
  const [url, setUrl] = useState("");
  useEffect(() => {
    const preview = URL.createObjectURL(file);
    setUrl(preview);
    return () => URL.revokeObjectURL(preview);
  }, [file]);

  return <li>
    {url && <img src={url} alt="" />}
    <span title={file.name}>{file.name}</span>
    <button type="button" className="button" onClick={remove} aria-label={t("Remove {nameValue}", { nameValue: file.name })}>{t("Remove")}</button>
  </li>;
}

export function DeferredMessages({ token, quota, messages, sessions }) {
  const { t, date, formatError } = useLocale();
  const [open, setOpen] = useState(false);
  const [attachments, setAttachments] = useState([]);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState("");
  const [receipt, setReceipt] = useState(false);
  // Retain the same key on a network retry, including an acknowledgement lost
  // after the daemon already persisted the message. Editing starts a new draft.
  const key = useRef(null);
  const workspaces = [...new Set(sessions.map((s) => s.cwd).filter(Boolean))];

  function edited() {
    key.current = null;
    setReceipt(false);
    setError("");
  }

  function attach(files) {
    if (!files.length || busy) return;
    if (files.some((file) => !["image/png", "image/jpeg", "image/webp"].includes(file.type))) {
      setError(new LocalizedError("Choose a PNG, JPEG or WebP image."));
      return;
    }
    const next = [...attachments, ...files.map((file) => ({ id: crypto.randomUUID(), file }))];
    if (next.length > 4 || next.reduce((sum, item) => sum + item.file.size, 0) > maxImageBytes) {
      setError(new LocalizedError("Attach up to 4 images with a combined size of up to 6 MiB."));
      return;
    }
    edited();
    setAttachments(next);
  }

  function paste(event) {
    const files = [...event.clipboardData.files].filter((file) => file.type.startsWith("image/"));
    if (!files.length) return;
    if (!event.clipboardData.getData("text/plain")) event.preventDefault();
    attach(files);
  }

  async function submit(event) {
    event.preventDefault();
    const form = event.currentTarget;
    const fields = new FormData(form);
    setBusy(true);
    setError("");
    setReceipt(false);
    try {
      key.current ??= { id: crypto.randomUUID(), account_id: quota.account_id };
      await postJson(endpoint, {
        ...key.current, cwd: fields.get("cwd").trim(), goal: fields.get("mode") === "goal",
        prompt: fields.get("prompt"), images: await Promise.all(attachments.map(({ file }) => readImage(file))),
      }, token);
      key.current = null;
      form.reset();
      setAttachments([]);
      setOpen(false);
      setReceipt(true);
    } catch (e) {
      setError(e);
    } finally {
      setBusy(false);
    }
  }

  async function cancel(id) {
    setBusy(true);
    setError("");
    setReceipt(false);
    try {
      await postJson(`${endpoint}/${encodeURIComponent(id)}/cancel`, {}, token);
    } catch (e) {
      setError(e);
    } finally {
      setBusy(false);
    }
  }

  return (
    <section className="panel deferred-messages" aria-label={t("Deferred messages")}>
      <div className="section-heading">
        <h2>{t("Deferred messages")}</h2>
        <button className="button" disabled={busy} aria-expanded={open} onClick={() => { if (!open) setReceipt(false); setOpen(!open); }}>
          {open ? t("Collapse") : t("New message")}
        </button>
      </div>
      <div className="deferred-body">
        <form hidden={!open} onSubmit={submit} onPaste={paste}>
          <fieldset disabled={busy}>
            <label>{t("Working directory")}<input onChange={edited} name="cwd" list="codex-workspaces" placeholder={t("Select or enter an absolute path")} required /></label>
            <datalist id="codex-workspaces">{workspaces.map((cwd) => <option key={cwd} value={cwd} />)}</datalist>
            <label>{t("Chat mode")}<select onChange={edited} name="mode"><option value="normal">{t("Normal chat")}</option><option value="goal">Goal</option></select></label>
            <label className="full">{t("Prompt")}<textarea onChange={edited} name="prompt" rows="4" placeholder={t("Describe the task and expected result")} required /></label>
            <label className="full">{t("Images (select or paste up to 4, 6 MiB total)")}<input name="images" type="file" accept="image/png,image/jpeg,image/webp" multiple onChange={(event) => {
                attach([...event.target.files]);
                event.target.value = "";
              }} />
            </label>
            {attachments.length > 0 && <ul className="draft-images full" aria-label={t("Attached images")}>
              {attachments.map(({ id, file }) => <ImageAttachment key={id} file={file} remove={() => {
                edited();
                setAttachments(attachments.filter((item) => item.id !== id));
              }} />)}
            </ul>}
            <div className="deferred-submit full">
              <button className="button primary" disabled={!quota?.account_id} type="submit">{t("Add to queue")}</button>
              <small className="muted">{quota?.account_id ? t("When the current account has quota, Relay opens a new chat in the selected directory and sends the message.") : t("Waiting for account information from Codex.")}</small>
            </div>
          </fieldset>
        </form>
        {error && <p className="notice" role="alert">{formatError(error)}</p>}
        {receipt && <p className="small" role="status">{t("Message added to the queue.")}</p>}
        {!messages.length && !open && <p className="muted small">{t("Prepare a prompt and images to send in a new chat when quota resets.")}</p>}
        {messages.length > 0 && <ul className="deferred-list">{messages.map((m) => (
          <li key={m.id}>
            <div><strong>{m.title}</strong><small>{m.goal ? "Goal" : t("Normal chat")} · {m.cwd} · {date(m.created_at)}{m.image_count > 0 && t(" · Images: {imageCount}", { imageCount: m.image_count })}</small>
              {m.thread_id && <small>{t("Chat ID") + " "}<code>{m.thread_id}</code></small>}
              {m.detail && <small>{m.detail}</small>}
            </div>
            <span className="badge">{t(states[m.status]) || m.status}</span>
            {m.status === "waiting" && <button type="button" className="button" disabled={busy} onClick={() => cancel(m.id)}>{t("Cancel")}</button>}
          </li>
        ))}</ul>}
      </div>
    </section>
  );
}
