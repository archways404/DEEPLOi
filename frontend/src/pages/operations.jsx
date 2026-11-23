import { useState } from "react";
import { useMutation, useQuery, useQueryClient } from "@tanstack/react-query";
import {
  AlertTriangle,
  Check,
  CloudCog,
  Container,
  ExternalLink,
  GitBranch,
  KeyRound,
  Network,
  Plus,
  Route as RouteIcon,
  Server,
  ShieldCheck,
  Square,
  TerminalSquare,
  Waypoints,
} from "lucide-react";
import { api, queries } from "../lib/api";
import {
  Button,
  Card,
  Dialog,
  EmptyState,
  ErrorState,
  Input,
  LoadingState,
  SelectField,
  Status,
} from "../components/ui";
import { formatTime, titleCase } from "../lib/utils";
import { LiveTerminal } from "../components/live-terminal";

export function DeploymentsPage({ embedded = false }) {
  const deployments = useQuery({
    queryKey: ["deployments"],
    queryFn: queries.deployments,
    refetchInterval: 5000,
  });
  const jobs = useQuery({
    queryKey: ["jobs"],
    queryFn: queries.jobs,
    refetchInterval: 3000,
  });
  const [selected, setSelected] = useState(null);
  const logs = useQuery({
    queryKey: ["deployment-logs", selected],
    queryFn: () => queries.deploymentLogs(selected, 500),
    enabled: Boolean(selected),
  });
  const selectedDeployment = deployments.data?.items.find((item) => item.id === selected);
  const client = useQueryClient();
  const cancel = useMutation({
    mutationFn: (id) => api(`/jobs/${id}/cancel`, { method: "POST" }),
    onSuccess: () => client.invalidateQueries({ queryKey: ["jobs"] }),
  });
  if (deployments.isLoading || jobs.isLoading)
    return <LoadingState label="Loading runtime work" />;
  if (deployments.error || jobs.error)
    return <ErrorState error={deployments.error || jobs.error} />;
  return (
    <div>
      <Header
        embedded={embedded}
        eyebrow="Runtime orchestration"
        title={embedded ? "Build and deployment logs" : "Deployments"}
        description="Immutable candidates, service health, bounded container logs, and durable background work in one view."
      />
      <section className="mt-6">
        <div className="mb-3 flex items-center justify-between">
          <h2 className="text-sm font-semibold uppercase tracking-[0.12em] text-muted">
            Runtime instances
          </h2>
          <span className="text-xs text-muted">
            {deployments.data.items.length} recorded
          </span>
        </div>
        <div className="grid gap-3">
          {deployments.data.items.length ? (
            deployments.data.items.map((item) => (
              <Card
                key={item.id}
                className="grid gap-4 p-4 sm:grid-cols-[auto_1fr_auto] sm:items-center"
              >
                <span className="grid size-10 place-items-center rounded-[var(--radius-sm)] bg-surface-muted">
                  <Container className="size-4 text-muted" />
                </span>
                <div className="min-w-0">
                  <div className="flex flex-wrap items-center gap-2">
                    <p className="font-semibold">
                      {item.project_name} · {item.environment_name}
                    </p>
                    <Status value={item.status} />
                    {item.active && <Status value="active" />}
                  </div>
                  <p className="mt-1 truncate font-mono text-xs text-muted">
                    {item.commit_sha.slice(0, 12)} · {item.engine} ·{" "}
                    {item.service_count} service
                    {item.service_count === 1 ? "" : "s"}
                  </p>
                </div>
                <Button
                  variant="secondary"
                  size="sm"
                  onClick={() => setSelected(item.id)}
                >
                  <TerminalSquare className="size-3.5" />
                  Logs
                </Button>
              </Card>
            ))
          ) : (
            <EmptyState
              icon={Container}
              title="No runtime deployments"
              description="A runtime instance appears after a release reaches its staging phase."
            />
          )}
        </div>
      </section>
      <section className="mt-8">
        <h2 className="mb-3 text-sm font-semibold uppercase tracking-[0.12em] text-muted">
          Durable jobs
        </h2>
        <div className="grid gap-3">
          {jobs.data.items.length ? (
            jobs.data.items.map((job) => (
              <Card
                key={job.id}
                className="grid gap-4 p-4 sm:grid-cols-[auto_1fr_auto] sm:items-center"
              >
                <span className="grid size-10 place-items-center rounded-[var(--radius-sm)] bg-surface-muted">
                  <TerminalSquare className="size-4 text-muted" />
                </span>
                <div className="min-w-0">
                  <div className="flex flex-wrap items-center gap-2">
                    <p className="font-mono text-sm font-semibold">
                      {job.job_type}
                    </p>
                    <Status value={job.status} />
                  </div>
                  <p className="mt-1 truncate text-xs text-muted">
                    Attempt {job.attempts} of {job.max_attempts} ·{" "}
                    {formatTime(job.updated_at)}
                  </p>
                  {job.error_message && (
                    <p className="mt-2 text-xs text-danger">
                      {job.error_message}
                    </p>
                  )}
                </div>
                {["queued", "running", "retrying"].includes(job.status) ? (
                  <Button
                    variant="secondary"
                    size="sm"
                    loading={cancel.isPending}
                    onClick={() => cancel.mutate(job.id)}
                  >
                    <Square className="size-3.5" />
                    Cancel
                  </Button>
                ) : (
                  <span className="text-xs text-muted">
                    {job.finished_at ? formatTime(job.finished_at) : ""}
                  </span>
                )}
              </Card>
            ))
          ) : (
            <EmptyState
              icon={TerminalSquare}
              title="No deployment jobs"
              description="Build, stage, verification, promotion, rollback, and cleanup work appears here."
            />
          )}
        </div>
      </section>
      <Dialog
        open={Boolean(selected)}
        onClose={() => setSelected(null)}
        title={selectedDeployment ? `${selectedDeployment.project_name} runtime` : "Deployment runtime"}
        description="Live output from every service in this deployment. Pause, filter, follow, copy, or save without exposing stored secret values."
        size="xl"
      >
        {logs.isLoading ? (
          <LoadingState label="Reading container logs" />
        ) : logs.error ? (
          <ErrorState error={logs.error} />
        ) : (
          <LiveTerminal
            key={selected}
            title={`${selectedDeployment?.project_name || 'deployment'}.${selectedDeployment?.environment_name || 'runtime'}`}
            initialEntries={logs.data?.items || [{ source: selectedDeployment?.project_name || 'runtime', available: true, logs: logs.data?.logs || '' }]}
            streamUrl={`/api/deployments/${selected}/logs/events?tail=500`}
          />
        )}
      </Dialog>
    </div>
  );
}

const integrationTypes = [
  {
    kind: "github",
    name: "GitHub",
    icon: GitBranch,
    description: "Repository access, webhooks, and commit status reporting.",
  },
  {
    kind: "nginx_ui",
    name: "Nginx UI",
    icon: Network,
    description:
      "Ingress, DNS, certificates, validation, and reload authority.",
  },
  {
    kind: "voidauth",
    name: "VoidAuth",
    icon: ShieldCheck,
    description: "Optional protected-route registration and group policy.",
  },
];

export function IntegrationsPage() {
  const query = useQuery({
    queryKey: ["integrations"],
    queryFn: queries.integrations,
  });
  const client = useQueryClient();
  const [editing, setEditing] = useState(null);
  const [form, setForm] = useState({
    kind: "github",
    name: "GitHub",
    base_url: "https://api.github.com",
    credential: "",
  });
  const save = useMutation({
    mutationFn: () => api("/integrations", { method: "POST", body: form }),
    onSuccess: () => {
      client.invalidateQueries({ queryKey: ["integrations"] });
      setEditing(null);
    },
  });
  const test = useMutation({
    mutationFn: (id) => api(`/integrations/${id}/test`, { method: "POST" }),
    onSuccess: () => client.invalidateQueries({ queryKey: ["integrations"] }),
  });
  if (query.isLoading) return <LoadingState />;
  return (
    <div>
      <Header
        eyebrow="External authority"
        title="Integrations"
        description="Connections are tested for capabilities. Reachability never implies permission to mutate resources."
      />
      <div className="mt-7 grid gap-4 lg:grid-cols-3">
        {integrationTypes.map((type) => {
          const item = query.data.items.find((i) => i.kind === type.kind);
          const Icon = type.icon;
          return (
            <Card key={type.kind} className="flex min-h-64 flex-col">
              <div className="flex items-start justify-between">
                <span className="grid size-10 place-items-center rounded-[var(--radius-sm)] bg-surface-muted">
                  <Icon className="size-5" />
                </span>
                <Status value={item?.status || "not_configured"} />
              </div>
              <h2 className="mt-5 text-lg font-semibold">{type.name}</h2>
              <p className="mt-2 text-sm leading-6 text-muted">
                {type.description}
              </p>
              {item?.last_error && (
                <p className="mt-3 text-xs text-danger">{item.last_error}</p>
              )}
              <div className="mt-auto flex gap-2 pt-5">
                <Button
                  variant="secondary"
                  size="sm"
                  onClick={() => {
                    setForm({
                      id: item?.id,
                      kind: type.kind,
                      name: type.name,
                      base_url:
                        item?.base_url ||
                        (type.kind === "github"
                          ? "https://api.github.com"
                          : ""),
                      credential: "",
                    });
                    setEditing(type);
                  }}
                >
                  {item ? "Configure" : "Connect"}
                </Button>
                {item && (
                  <Button
                    size="sm"
                    loading={test.isPending}
                    onClick={() => test.mutate(item.id)}
                  >
                    Test
                  </Button>
                )}
              </div>
            </Card>
          );
        })}
      </div>
      <Card className="mt-5 bg-warning-soft">
        <div className="flex gap-3 text-warning">
          <AlertTriangle className="mt-0.5 size-5 shrink-0" />
          <div>
            <h2 className="font-semibold">VoidAuth automation contract</h2>
            <p className="mt-2 text-sm leading-6">
              If the installed VoidAuth version does not provide a safe service
              credential, protected routes remain in manual-action-required
              state. DEPLj never stores an owner's browser cookie or claims a
              public route is protected without verification.
            </p>
          </div>
        </div>
      </Card>
      <Dialog
        open={Boolean(editing)}
        onClose={() => setEditing(null)}
        title={`Configure ${editing?.name || "integration"}`}
        description="Credentials are encrypted at rest and never returned by the API."
        actions={
          <>
            <Button variant="secondary" onClick={() => setEditing(null)}>
              Cancel
            </Button>
            <Button loading={save.isPending} onClick={() => save.mutate()}>
              Save connection
            </Button>
          </>
        }
      >
        <div className="grid gap-4">
          <Input
            label="Connection name"
            value={form.name}
            onChange={(e) => setForm({ ...form, name: e.target.value })}
          />
          <Input
            label="Base URL"
            type="url"
            value={form.base_url}
            onChange={(e) => setForm({ ...form, base_url: e.target.value })}
          />
          <Input
            label="Service token or credential"
            type="password"
            value={form.credential}
            onChange={(e) => setForm({ ...form, credential: e.target.value })}
            hint="Leave blank to keep the existing encrypted value."
          />
          {save.error && <ErrorState error={save.error} />}
        </div>
      </Dialog>
    </div>
  );
}

export function RoutesPage({ embedded = false }) {
  const routes = useQuery({ queryKey: ["routes"], queryFn: queries.routes });
  const environments = useQuery({
    queryKey: ["all-environments"],
    queryFn: queries.allEnvironments,
  });
  const client = useQueryClient();
  const [open, setOpen] = useState(false);
  const [form, setForm] = useState({
    environment_id: "",
    domain: "",
    path: "/",
    tls_mode: "existing",
    certificate_ref: "",
    dns_mode: "none",
    dns_value: "",
    protection_mode: "public",
    allowed_groups: [],
  });
  const save = useMutation({
    mutationFn: () => api("/routes", { method: "POST", body: form }),
    onSuccess: () => {
      client.invalidateQueries({ queryKey: ["routes"] });
      setOpen(false);
    },
  });
  if (routes.isLoading || environments.isLoading) return <LoadingState />;
  if (routes.error || environments.error)
    return <ErrorState error={routes.error || environments.error} />;
  return (
    <div>
      <div className="flex flex-wrap items-end justify-between gap-4">
        <Header
          embedded={embedded}
          eyebrow="Nginx UI reconciliation"
          title={embedded ? "Project routes" : "Routes"}
          description="Desired and observed state remain separate. Only owned resources are reconciled."
        />
        <Button
          disabled={!environments.data.items.length}
          onClick={() => {
            setForm({
              ...form,
              environment_id:
                form.environment_id || environments.data.items[0]?.id || "",
            });
            setOpen(true);
          }}
        >
          <Plus className="size-4" />
          Add route
        </Button>
      </div>
      <div className="mt-6 grid gap-4">
        {routes.data.items.length ? (
          routes.data.items.map((route) => (
            <Card
              key={route.id}
              className="grid gap-4 sm:grid-cols-[auto_1fr_auto] sm:items-center"
            >
              <span className="grid size-10 place-items-center rounded-[var(--radius-sm)] bg-surface-muted">
                <RouteIcon className="size-4" />
              </span>
              <div>
                <div className="flex flex-wrap items-center gap-2">
                  <p className="font-mono text-sm font-semibold">
                    {route.domain}
                    {route.path}
                  </p>
                  <Status value={route.status} />
                </div>
                <p className="mt-2 text-xs text-muted">
                  {route.project_name} · {route.environment_name} ·{" "}
                  {titleCase(route.tls_mode)} TLS ·{" "}
                  {route.protection_mode === "voidauth"
                    ? "VoidAuth protected"
                    : "Public"}
                </p>
              </div>
              <a
                className="inline-flex min-h-9 items-center justify-center rounded-[var(--radius-sm)] px-3 hover:bg-surface-muted"
                href={`https://${route.domain}${route.path}`}
                target="_blank"
                rel="noreferrer"
                aria-label={`Open ${route.domain}`}
              >
                <ExternalLink className="size-4" />
              </a>
            </Card>
          ))
        ) : (
          <EmptyState
            icon={Waypoints}
            title="No routes configured"
            description="Create a domain route after an environment and Nginx UI connection are ready."
          />
        )}
      </div>
      <Dialog
        open={open}
        onClose={() => setOpen(false)}
        title="Create a managed route"
        description="Nginx UI owns certificates and applies configuration only after validation."
        actions={
          <>
            <Button variant="secondary" onClick={() => setOpen(false)}>
              Cancel
            </Button>
            <Button
              disabled={!form.environment_id || !form.domain}
              loading={save.isPending}
              onClick={() => save.mutate()}
            >
              Save desired route
            </Button>
          </>
        }
      >
        <div className="grid gap-4">
          <SelectField
            label="Environment"
            value={form.environment_id}
            onChange={(value) => setForm({ ...form, environment_id: value })}
            options={environments.data.items.map((environment) => ({
              value: environment.id,
              label: `${environment.project_name} · ${environment.name}`,
            }))}
          />
          <Input
            label="Domain"
            placeholder="app.example.com"
            value={form.domain}
            onChange={(e) => setForm({ ...form, domain: e.target.value })}
          />
          <Input
            label="Path"
            value={form.path}
            onChange={(e) => setForm({ ...form, path: e.target.value })}
          />
          <Input
            label="Existing certificate reference"
            value={form.certificate_ref}
            onChange={(e) =>
              setForm({ ...form, certificate_ref: e.target.value })
            }
          />
          <div>
            <p className="mb-2 text-sm font-medium">Access policy</p>
            <div className="grid grid-cols-2 gap-2" role="radiogroup">
              {[
                ["public", "Public"],
                ["voidauth", "VoidAuth"],
              ].map(([value, label]) => (
                <button
                  key={value}
                  type="button"
                  role="radio"
                  aria-checked={form.protection_mode === value}
                  className={`flex min-h-11 items-center justify-between rounded-[var(--radius-sm)] border px-3 text-sm ${form.protection_mode === value ? "border-accent bg-accent-soft" : ""}`}
                  onClick={() => setForm({ ...form, protection_mode: value })}
                >
                  {label}
                  {form.protection_mode === value && (
                    <Check className="size-4" />
                  )}
                </button>
              ))}
            </div>
          </div>
          {save.error && <ErrorState error={save.error} />}
        </div>
      </Dialog>
    </div>
  );
}

export function ActivityPage() {
  const audit = useQuery({
    queryKey: ["audit"],
    queryFn: queries.audit,
    refetchInterval: 10000,
  });
  if (audit.isLoading) return <LoadingState />;
  return (
    <div>
      <Header
        eyebrow="Mutation ledger"
        title="Activity"
        description="Security-relevant control-plane changes are append-only and identify their actor, target, and outcome."
      />
      <div className="mt-6 overflow-hidden rounded-[var(--radius-lg)] border">
        <div className="overflow-x-auto">
          <table className="w-full min-w-[48rem] text-left text-sm">
            <thead className="bg-surface-muted text-xs text-muted">
              <tr>
                <th className="px-4 py-3">Time</th>
                <th className="px-4 py-3">Action</th>
                <th className="px-4 py-3">Target</th>
                <th className="px-4 py-3">Actor</th>
                <th className="px-4 py-3">Outcome</th>
              </tr>
            </thead>
            <tbody className="divide-y bg-surface">
              {audit.data.items.map((event) => (
                <tr key={event.id}>
                  <td className="whitespace-nowrap px-4 py-4 text-xs text-muted">
                    {formatTime(event.created_at)}
                  </td>
                  <td className="px-4 py-4 font-mono text-xs font-semibold">
                    {event.action}
                  </td>
                  <td className="px-4 py-4 text-muted">
                    {event.target_type}
                    {event.target_id ? ` · ${event.target_id.slice(0, 8)}` : ""}
                  </td>
                  <td className="px-4 py-4 text-muted">{event.actor_type}</td>
                  <td className="px-4 py-4">
                    <Status value={event.outcome} />
                  </td>
                </tr>
              ))}
            </tbody>
          </table>
        </div>
      </div>
    </div>
  );
}

export function SettingsPage() {
  const diagnostics = useQuery({
    queryKey: ["diagnostics"],
    queryFn: queries.diagnostics,
    refetchInterval: 30000,
  });
  if (diagnostics.isLoading) return <LoadingState />;
  if (diagnostics.error)
    return <ErrorState error={diagnostics.error} retry={diagnostics.refetch} />;
  const data = diagnostics.data;
  const checks = [
    {
      name: "database",
      label: "SQLite database",
      available: data.database.available,
      detail: "Migrated control-plane state",
    },
    {
      name: "worker",
      label: "Durable job worker",
      available: data.worker.available,
      detail: "Heartbeat observed within five seconds",
    },
    ...data.dependencies.map((item) => ({
      ...item,
      label: titleCase(item.name),
    })),
  ];
  return (
    <div>
      <Header
        eyebrow="Installation readiness"
        title="Settings"
        description="The control plane reports partial configuration instead of accepting it silently."
      />
      <div className="mt-7 grid gap-5 lg:grid-cols-[1.4fr_1fr]">
        <Card>
          <div className="flex items-start justify-between">
            <div>
              <h2 className="text-lg font-semibold">Required release checks</h2>
              <p className="mt-2 text-sm text-muted">
                Database, worker, Docker, Compose, and Git must all be available
                before this installation is production-ready.
              </p>
            </div>
            <Status value={data.ready ? "ready" : "manual_action_required"} />
          </div>
          <div className="mt-6 divide-y">
            {checks.map((item) => (
              <div
                key={item.name}
                className="flex items-center justify-between gap-4 py-4"
              >
                <div className="flex items-center gap-3">
                  <span className="grid size-9 place-items-center rounded-[var(--radius-sm)] bg-surface-muted">
                    {item.name === "docker" ? (
                      <Container className="size-4" />
                    ) : item.name === "compose" ? (
                      <CloudCog className="size-4" />
                    ) : item.name === "git" ? (
                      <GitBranch className="size-4" />
                    ) : (
                      <Server className="size-4" />
                    )}
                  </span>
                  <div>
                    <p className="text-sm font-semibold">{item.label}</p>
                    <p className="mt-1 max-w-lg truncate text-xs text-muted">
                      {item.version || item.detail}
                    </p>
                  </div>
                </div>
                <Status value={item.available ? "ready" : "failed"} />
              </div>
            ))}
          </div>
        </Card>
        <div className="grid content-start gap-5">
          <Card>
            <Server className="size-5 text-muted" />
            <p className="mt-4 text-xs font-semibold uppercase tracking-[0.12em] text-muted">
              Control-plane origin
            </p>
            <p className="mt-2 break-all font-mono text-sm font-semibold">
              {data.public_url}
            </p>
            <p className="mt-4 text-xs font-semibold uppercase tracking-[0.12em] text-muted">
              Deployment host
            </p>
            <p className="mt-2 font-mono text-lg font-semibold">
              {data.host_address}
            </p>
            <p className="mt-2 text-xs text-muted">
              Managed ports {data.port_range.start}-{data.port_range.end}
            </p>
          </Card>
          <Card>
            <KeyRound className="size-5 text-muted" />
            <h2 className="mt-4 font-semibold">Backup boundary</h2>
            <p className="mt-2 text-sm leading-6 text-muted">
              Back up the SQLite database, DEPLj configuration, and master key
              together. A database backup without the key cannot recover
              encrypted values.
            </p>
          </Card>
          <Card className="bg-danger-soft">
            <div className="flex gap-3 text-danger">
              <AlertTriangle className="mt-0.5 size-5 shrink-0" />
              <div>
                <h2 className="font-semibold">Docker socket authority</h2>
                <p className="mt-2 text-sm leading-6">
                  The mounted Docker socket provides root-equivalent control of
                  the host. Restrict this UI to authenticated TLS access.
                </p>
              </div>
            </div>
          </Card>
        </div>
      </div>
    </div>
  );
}

function Header({ eyebrow, title, description, embedded = false }) {
  return (
    <header>
      <p className="text-sm font-semibold text-accent">{eyebrow}</p>
      <h1
        className={`mt-2 font-semibold tracking-tight ${embedded ? "text-2xl" : "text-4xl"}`}
      >
        {title}
      </h1>
      <p className="mt-2 max-w-2xl text-sm leading-6 text-muted">
        {description}
      </p>
    </header>
  );
}
