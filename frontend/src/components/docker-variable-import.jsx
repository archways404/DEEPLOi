import { useId, useState } from "react";
import { useMutation } from "@tanstack/react-query";
import { api } from "../lib/api";
import { parseEnvironmentImport } from "../lib/environment-import";
import { Button, Dialog, ErrorState, Textarea } from "./ui";

export function DockerVariableImportDialog({ destination, path, existing, onClose, onSaved }) {
  const [source, setSource] = useState("");
  const formId = useId();
  const save = useMutation({
    gcTime: 0,
    mutationFn: (items) => api(path, { method: "PUT", body: { items } }),
    onSuccess: ({ count }) => {
      return onSaved(count);
    },
  });
  let items = [];
  let parseError = null;
  try {
    items = parseEnvironmentImport(source);
  } catch (error) {
    parseError = error.message;
  }
  const existingNames = new Set(existing.map((item) => item.runtime_name));
  const replacements = items.filter(({ name }) => existingNames.has(name)).length;

  function submit(event) {
    event.preventDefault();
    if (!items.length || save.isPending) return;
    save.mutate(items);
  }

  function dismiss() {
    if (!save.isPending) onClose();
  }

  return <Dialog open onClose={dismiss} title={`Import .env into ${destination}`}
    description="Paste one NAME=value assignment per line. New keys are runtime variables. Replacements keep their existing runtime or build setting."
    actions={<><Button variant="secondary" onClick={onClose} disabled={save.isPending}>Cancel</Button>
      <Button type="submit" form={formId} disabled={!items.length} loading={save.isPending}>Import variables</Button></>}>
    <form id={formId} onSubmit={submit} className="space-y-3">
      <Textarea label=".env contents" value={source} onChange={(event) => setSource(event.target.value)} maxLength={131072}
        className="min-h-36 font-mono" autoComplete="off" spellCheck={false} disabled={save.isPending} error={parseError}
        hint="Comments and quoted values are supported. Variable references stay literal." />
      {items.length > 0 && <div className="space-y-2">
        <p role="status" className="text-xs text-muted">{items.length - replacements} new, {replacements} to replace</p>
        <ul aria-label="Variable names to import" className="flex max-h-32 flex-wrap gap-2 overflow-auto text-xs">{items.map(({ name }) => <li key={name} className="break-all rounded border px-2 py-1 font-mono">{name}</li>)}</ul>
      </div>}
      {save.error && <ErrorState error={save.error} />}
    </form>
  </Dialog>;
}
