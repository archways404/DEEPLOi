import { GitHubAppDialog } from '../components/github-app-dialog';
import { GitHubDeviceDialog } from '../components/github-device-dialog';
import { OperationalNotifications } from '../components/operational-notifications';
import { DepljUpdates } from '../components/deplj-updates';
import { useEffect, useState } from "react";
import { RoutePreflight } from '../components/route-preflight';
import { keepPreviousData, useMutation, useQuery, useQueryClient } from "@tanstack/react-query";
import { Link, useSearchParams } from "react-router";
import {
  AlertTriangle,
  Check,
  CloudCog,
  Container,
  ExternalLink,
  FileSearch,
  Flag,
  GitBranch,
  KeyRound,
  Network,
  Download,
  Plus,
  Route as RouteIcon,
  RefreshCw,
  Server,
  ShieldCheck,
  Square,
  TerminalSquare,
  Trash2,
  Waypoints,
} from "lucide-react";
import { useAuth } from "../app/providers";
import { api, downloadApi, queries } from "../lib/api";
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
  const [searchParams, setSearchParams] = useSearchParams();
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
  const inspected = searchParams.get("inspect");
  const selected = inspected ? null : searchParams.get("focus");
  function selectDeployment(id, view = "focus") {
    const next = new URLSearchParams(searchParams);
    next.delete("focus");
    next.delete("inspect");
    if (id) next.set(view, id);
    setSearchParams(next, { replace: !id, preventScrollReset: true });
  }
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
                <div className="flex flex-wrap gap-2">
                  <Button variant="secondary" size="sm" onClick={() => selectDeployment(item.id, "inspect")}>Inspect</Button>
                  <Button variant="secondary" size="sm" onClick={() => selectDeployment(item.id)}>
                    <TerminalSquare className="size-3.5" aria-hidden="true" />
                    Logs
                  </Button>
                </div>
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
        onClose={() => selectDeployment(null)}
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
            onDock={() => selectDeployment(null)}
            title={`${selectedDeployment?.project_name || 'deployment'}.${selectedDeployment?.environment_name || 'runtime'}`}
            initialEntries={logs.data?.items || [{ source: selectedDeployment?.project_name || 'runtime', available: true, logs: logs.data?.logs || '' }]}
            streamUrl={`/api/deployments/${encodeURIComponent(selected)}/logs/events?tail=500`}
          />
        )}
      </Dialog>
      {inspected && <RuntimeInspection key={inspected} deploymentId={inspected}
        projectId={deployments.data.items.find((item) => item.id === inspected)?.project_id}
        onClose={() => selectDeployment(null)} onLogs={() => selectDeployment(inspected)} />}
    </div>
  );
}

function RuntimeInspection({ deploymentId, projectId, onClose, onLogs }) {
  const query = useQuery({
    queryKey: ["deployment", deploymentId],
    queryFn: () => queries.deployment(deploymentId),
    refetchInterval: 10000,
  });
  const deployment = query.data?.deployment;
  return <Dialog open onClose={onClose} title={deployment ? `${deployment.project_name} deployment` : "Inspect deployment"}
    description="Recorded runtime placement, service ports, and readiness checks." size="lg"
    actions={<><Button variant="secondary" onClick={onLogs}>Open logs</Button><Button onClick={onClose}>Done</Button></>}>
    {query.isLoading ? <LoadingState label="Reading deployment" /> : query.error ? <ErrorState error={query.error} retry={query.refetch} /> : <div className="space-y-5">
      <dl className="grid gap-3 rounded-[var(--radius-md)] border bg-surface-inset p-4 text-sm sm:grid-cols-2">
        <div><dt className="text-xs text-muted">Docker destination</dt><dd className="mt-1 break-words font-medium">{deployment.docker_destination_name}</dd></div>
        <div><dt className="text-xs text-muted">Environment</dt><dd className="mt-1 font-medium">{deployment.environment_name}</dd></div>
        <div><dt className="text-xs text-muted">Runtime</dt><dd className="mt-1 break-all font-mono text-xs">{deployment.runtime_name}</dd></div>
        <div><dt className="text-xs text-muted">Status</dt><dd className="mt-1"><Status value={deployment.status} /></dd></div>
      </dl>
      {projectId && <Link className="text-sm font-semibold text-accent hover:underline" to={`/projects/${encodeURIComponent(projectId)}/releases/${encodeURIComponent(deployment.release_id)}`}>Open release</Link>}
      <section aria-label="Deployment services">
        <h3 className="mb-2 text-sm font-semibold">Services</h3>
        {query.data.services.length ? <ul className="divide-y rounded-[var(--radius-sm)] border">{query.data.services.map((service) => <li key={service.id} className="flex flex-wrap items-start justify-between gap-2 p-3">
          <div className="min-w-0"><p className="break-all font-mono text-sm font-medium">{service.name}</p><p className="mt-1 break-all text-xs text-muted">{service.host_port > 0 ? `${service.host_address}:${service.host_port} → ${service.internal_port}` : "No published port"}</p></div>
          <Status value={service.health_status} />
        </li>)}</ul> : <p className="text-sm text-muted">No services recorded yet.</p>}
      </section>
      <section aria-label="Readiness checks">
        <h3 className="mb-2 text-sm font-semibold">Readiness checks</h3>
        {query.data.health_checks.length ? <ul className="divide-y rounded-[var(--radius-sm)] border">{query.data.health_checks.map((check) => <li key={check.id} className="flex flex-wrap items-start justify-between gap-2 p-3">
          <div className="min-w-0"><p className="break-all font-mono text-xs">{check.target}</p><p className="mt-1 text-xs text-muted">{formatTime(check.checked_at)}{check.status_code != null && ` / HTTP ${check.status_code}`}{check.latency_ms != null && ` / ${check.latency_ms} ms`}</p>{check.detail && <p className="mt-1 break-words text-xs text-muted">{check.detail}</p>}</div>
          <Status value={check.status} />
        </li>)}</ul> : <p className="text-sm text-muted">No readiness checks recorded yet.</p>}
      </section>
    </div>}
  </Dialog>;
}

const integrationTypes = [
  {
    kind: "github",
    name: "GitHub",
    icon: GitBranch,
    description: "Connect a GitHub account to browse repositories and fetch code for deployments.",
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
  {
    kind: "checkgate",
    name: "CheckGate",
    icon: Flag,
    description: "Check whether an environment’s SDK key can read its feature flags.",
  },
];

export function IntegrationsPage() {
  const [params] = useSearchParams();
  const oauthOutcome = params.get("github_oauth");
  const publicDemo = Boolean(useAuth().bootstrap?.public_demo);
  const query = useQuery({
    queryKey: ["integrations"],
    queryFn: queries.integrations,
  });
  const client = useQueryClient();
  const [appOpen, setAppOpen] = useState(false);
  const [editing, setEditing] = useState(null);
  const [removing, setRemoving] = useState(null);
  const [form, setForm] = useState({
    kind: "github",
    name: "GitHub",
    base_url: "https://api.github.com",
    credential: "",
  });
  function configure(type, item) {
    save.reset();
    setForm({
      id: item?.id,
      kind: type.kind,
      name: item?.name || (["github", "checkgate"].includes(type.kind) ? "" : type.name),
      base_url: item?.base_url || (type.kind === "github" ? "https://api.github.com" : ""),
      credential: "",
    });
    setEditing(type);
  }
  function closeEditor() {
    setEditing(null);
    setForm((current) => ({ ...current, credential: "" }));
  }
  const save = useMutation({
    gcTime: 0,
    mutationFn: () => api("/integrations", { method: "POST", body: { ...form, credential: form.credential.trim() } }),
    onSuccess: () => {
      client.invalidateQueries({ queryKey: ["integrations"] });
      if (form.id) client.removeQueries({ queryKey: ["github-repositories", form.id] });
      closeEditor();
    },
  });
  const oauth = useMutation({
    mutationFn: () => api("/integrations/github/oauth/start", { method: "POST" }),
    onSuccess: ({ url }) => window.location.assign(url),
  });
  const [deviceFlow, setDeviceFlow] = useState(null);
  const device = useMutation({
    mutationFn: () => api("/integrations/github/device/start", { method: "POST" }),
    onSuccess: setDeviceFlow,
  });
  const closeDevice = useMutation({
    mutationFn: (id) => api(`/integrations/github/device/${id}`, { method: "DELETE" }),
    onSettled: () => client.invalidateQueries({ queryKey: ["integrations"] }),
  });
  const test = useMutation({
    mutationFn: (id) => api(`/integrations/${id}/test`, { method: "POST" }),
    onSuccess: () => client.invalidateQueries({ queryKey: ["integrations"] }),
  });
  const remove = useMutation({
    mutationFn: (id) => api(`/integrations/${id}`, { method: "DELETE" }),
    onSuccess: (_, id) => {
      setRemoving(null);
      client.invalidateQueries({ queryKey: ["integrations"] });
      client.removeQueries({ queryKey: ["github-repositories", id] });
    },
  });
  if (query.isLoading) return <LoadingState />;
  if (query.error) return <ErrorState error={query.error} retry={query.refetch} />;
  const checkGateType = integrationTypes.find((type) => type.kind === "checkgate");
  const checkGateConnections = query.data.items.filter((item) => item.kind === "checkgate");
  const editingCheckGate = form.kind === "checkgate";
  const savedCheckGate = checkGateConnections.find((item) => item.id === form.id);
  const requiresKey = (form.kind === "github" && !form.id) || (
    editingCheckGate && form.base_url.trim().replace(/\/+$/, "") !== savedCheckGate?.base_url
  );

  return (
    <div>
      <Header
        eyebrow="External authority"
        title="Integrations"
        description="Connections are tested for capabilities. Reachability never implies permission to mutate resources."
      />
      {["connected", "cancelled", "failed"].includes(oauthOutcome) && (
        <p className="mt-4 text-sm" role="status">{{
          connected: "GitHub account connected.",
          cancelled: "GitHub authorization was cancelled.",
          failed: "GitHub authorization could not be completed. Try connecting again.",
        }[oauthOutcome]}</p>
      )}
      {oauth.error && <ErrorState error={oauth.error} />}
      {device.error && <ErrorState error={device.error} />}
      {deviceFlow && <GitHubDeviceDialog flow={deviceFlow} onClose={() => {
        setDeviceFlow(null);
        closeDevice.mutate(deviceFlow.id);
      }} />}
      {!publicDemo && <div className="mt-5 flex flex-wrap gap-2">
        {query.data.github_device_enabled && (
          <Button loading={device.isPending} onClick={() => device.mutate()}>
            <GitBranch className="size-4" aria-hidden="true" />Connect GitHub with a code
          </Button>
        )}
        {query.data.github_oauth_enabled && (
          <Button loading={oauth.isPending} onClick={() => oauth.mutate()}>
            <GitBranch className="size-4" aria-hidden="true" />Connect with GitHub
          </Button>
        )}
        <Button variant={(query.data.github_oauth_enabled || query.data.github_device_enabled) ? "secondary" : "primary"} onClick={() => configure(integrationTypes[0])}>
          <Plus className="size-4" aria-hidden="true" />{(query.data.github_oauth_enabled || query.data.github_device_enabled) ? "Add GitHub token" : "Add GitHub account"}
        </Button>
        <Button variant="secondary" onClick={() => setAppOpen(true)}>Connect GitHub App</Button>
        {checkGateConnections.length > 0 && <Button variant="secondary" onClick={() => configure(checkGateType)}>
          <Plus className="size-4" aria-hidden="true" />Add CheckGate environment
        </Button>}
      </div>}
      {appOpen && <GitHubAppDialog onClose={() => setAppOpen(false)} />}
      <div className="mt-5 grid gap-4 lg:grid-cols-3">
        {integrationTypes.flatMap((type) => {
          const matching = query.data.items.filter((item) => item.kind === type.kind);
          return (matching.length ? matching : [null]).map((item) => ({ type, item }));
        }).map(({ type, item }) => {
          const Icon = type.icon;
          const isCheckGate = type.kind === "checkgate";
          return (
            <Card key={item?.id || type.kind} className="flex min-h-64 flex-col">
              <div className="flex items-start justify-between">
                <span className="grid size-10 place-items-center rounded-[var(--radius-sm)] bg-surface-muted">
                  <Icon className="size-5" />
                </span>
                <Status value={item?.status || "not_configured"} />
              </div>
              <h2 className="mt-5 break-words text-lg font-semibold">{item && (type.kind === "github" || isCheckGate) ? item.name : type.name}</h2>
              <p className="mt-2 text-sm leading-6 text-muted">
                {type.description}
              </p>
              {item?.github_app && <p className="mt-2 break-all text-sm text-muted">
                GitHub App repository <span className="font-mono text-foreground">{item.config.github_app.owner}/{item.config.github_app.repository}</span>
              </p>}
              {isCheckGate && item?.checkgate_snapshot && (
                <p className="mt-3 text-sm text-foreground">{item.checkgate_snapshot}</p>
              )}
              {isCheckGate && item?.checkgate_environment_id && (
                <p className="mt-1 break-all text-xs text-muted">Environment ID {item.checkgate_environment_id}</p>
              )}
              {isCheckGate && item?.status === "connected" && !item.checkgate_environment_id && (
                <p className="mt-1 text-xs text-muted">Test the SDK key to verify its environment before linking it.</p>
              )}
              {isCheckGate && item?.last_checked_at && (
                <p className="mt-1 text-xs text-muted">Last checked {formatTime(item.last_checked_at)}</p>
              )}
              {test.variables === item?.id && test.error && <ErrorState error={test.error} />}
              {item?.last_error && (
                <p className="mt-3 text-xs text-danger">{item.last_error}</p>
              )}
              <div className="mt-auto flex flex-wrap items-center gap-2 pt-5">
                {isCheckGate && item?.base_url && (
                  <a className="inline-flex min-h-[var(--control-sm)] items-center gap-1.5 px-2 text-sm text-accent-strong hover:underline"
                    href={item.base_url} target="_blank" rel="noreferrer">
                    Open CheckGate <ExternalLink className="size-3.5" aria-hidden="true" />
                  </a>
                )}
                {!publicDemo && item?.github_oauth && query.data.github_oauth_enabled && (
                  <Button variant="secondary" size="sm" loading={oauth.isPending} onClick={() => oauth.mutate()}>
                    Reconnect via GitHub
                  </Button>
                )}
                {!publicDemo && !item?.github_oauth && !item?.github_app && (item || type.kind !== "github") && <Button variant="secondary" size="sm" onClick={() => configure(type, item)}>
                  {item ? "Configure" : "Connect"}
                </Button>}
                {!publicDemo && item && (
                  <Button
                    size="sm"
                    loading={test.isPending}
                    onClick={() => test.mutate(item.id)}
                  >
                    Test
                  </Button>
                )}
                {!publicDemo && item && (
                  <Button variant="danger" size="sm" onClick={() => setRemoving(item)}>
                    <Trash2 className="size-4" aria-hidden="true" />Remove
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
        onClose={() => { if (!save.isPending) closeEditor(); }}
        title={editing?.kind === "github" && !form.id ? "Add GitHub account"
          : editingCheckGate && !form.id ? "Add CheckGate environment" : `Configure ${editing?.name || "integration"}`}
        description="Credentials are encrypted at rest and never returned by the API."
        actions={
          <>
            <Button variant="secondary" onClick={closeEditor} disabled={save.isPending}>
              Cancel
            </Button>
            <Button loading={save.isPending} disabled={!form.name.trim() || (editingCheckGate && !form.base_url.trim()) || (requiresKey && !form.credential.trim())} onClick={() => save.mutate()}>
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
          {form.kind !== "github" && <Input
            label={editingCheckGate ? "CheckGate URL" : "Base URL"}
            hint={editingCheckGate ? "Use the CheckGate server URL reachable from DEPLj." : undefined}
            type="url"
            value={form.base_url}
            onChange={(e) => setForm({ ...form, base_url: e.target.value })}
          />}
          <Input
            label={form.kind === "github" ? "GitHub personal access token" : editingCheckGate ? "CheckGate SDK key" : "Service token or credential"}
            autoComplete="new-password"
            type="password"
            value={form.credential}
            onChange={(e) => setForm({ ...form, credential: e.target.value })}
            hint={form.kind === "github" ? (form.id ? "Leave blank to keep the current token." : "Use a fine-grained token with read-only Contents access to the repositories you want to deploy.") : editingCheckGate && requiresKey ? "Use an SDK key from the CheckGate environment you want to test." : "Leave blank to keep the existing encrypted value."}
          />
          {save.error && <ErrorState error={save.error} />}
        </div>
      </Dialog>
      <Dialog
        open={Boolean(removing)}
        onClose={() => setRemoving(null)}
        title="Remove integration"
        description={`Remove ${removing?.name || "this connection"} and its encrypted credential from DEPLj.`}
        destructive
        actions={
          <>
            <Button variant="secondary" onClick={() => setRemoving(null)}>Keep connection</Button>
            <Button variant="danger" loading={remove.isPending} onClick={() => remove.mutate(removing.id)}>
              <Trash2 className="size-4" aria-hidden="true" />Remove integration
            </Button>
          </>
        }
      >
        <p className="text-sm leading-6 text-muted">Connections still referenced by a project or managed external resource must be detached before they can be removed.</p>
        {remove.error && <div className="mt-4"><ErrorState error={remove.error} /></div>}
      </Dialog>
    </div>
  );
}

export function RoutesPage({ embedded = false }) {
  const { bootstrap } = useAuth();
  const publicDemo = Boolean(bootstrap?.public_demo);
  const [searchParams] = useSearchParams();
  const focusedRouteId = searchParams.get("focus");
  const routes = useQuery({ queryKey: ["routes"], queryFn: queries.routes });
  const environments = useQuery({
    queryKey: ["all-environments"],
    queryFn: queries.allEnvironments,
  });
  const client = useQueryClient();
  const [open, setOpen] = useState(false);
  const [form, setForm] = useState({
    environment_id: "",
    service_name: "",
    domain: "",
    path: "/",
    tls_mode: "acme",
    certificate_ref: "",
    dns_mode: "none",
    dns_value: "",
    protection_mode: "public",
    allowed_groups_text: "",
  });
  const save = useMutation({
    mutationFn: () => {
      const { allowed_groups_text, ...route } = form;
      return api("/routes", {
        method: "POST",
        body: {
          ...route,
          allowed_groups: allowed_groups_text
            .split(",")
            .map((group) => group.trim())
            .filter(Boolean),
        },
      });
    },
    onSuccess: () => {
      client.invalidateQueries({ queryKey: ["routes"] });
      setOpen(false);
    },
  });
  useEffect(() => {
    if (!focusedRouteId || !routes.data) return;
    const target = document.getElementById(`route-${focusedRouteId}`);
    target?.scrollIntoView({ block: "center", behavior: "smooth" });
    target?.focus({ preventScroll: true });
  }, [focusedRouteId, routes.data]);
  if (routes.isLoading || environments.isLoading) return <LoadingState />;
  if (routes.error || environments.error)
    return <ErrorState error={routes.error || environments.error} />;
  const selectedEnvironment = environments.data.items.find(
    (environment) => environment.id === form.environment_id,
  );
  return (
    <div>
      <div className="flex flex-wrap items-end justify-between gap-4">
        <Header
          embedded={embedded}
          eyebrow="Nginx UI reconciliation"
          title={embedded ? "Project routes" : "Routes"}
          description="Desired and observed state remain separate. Only owned resources are reconciled."
        />
        {!publicDemo && (
          <Button
            disabled={!environments.data.items.length}
            onClick={() => {
              setForm({
                ...form,
                environment_id:
                  form.environment_id || environments.data.items[0]?.id || "",
                service_name:
                  form.service_name ||
                  environments.data.items[0]?.route_targets?.[0]?.name ||
                  "",
              });
              setOpen(true);
            }}
          >
            <Plus className="size-4" />
            Add route
          </Button>
        )}
      </div>
      <div className="mt-6 grid gap-4">
        {routes.data.items.length ? (
          routes.data.items.map((route) => (
            <ManagedRouteCard key={route.id} route={route} publicDemo={publicDemo} focused={route.id === focusedRouteId} />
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
              disabled={
                !form.environment_id ||
                !form.service_name ||
                !form.domain ||
                (form.tls_mode === "existing" && !form.certificate_ref)
              }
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
            onChange={(value) => {
              const environment = environments.data.items.find(
                (item) => item.id === value,
              );
              setForm({
                ...form,
                environment_id: value,
                service_name: environment?.route_targets?.[0]?.name || "",
              });
            }}
            options={environments.data.items.map((environment) => ({
              value: environment.id,
              label: `${environment.project_name} · ${environment.name}`,
            }))}
          />
          <SelectField
            label="Routed service"
            value={form.service_name}
            onChange={(value) => setForm({ ...form, service_name: value })}
            options={(selectedEnvironment?.route_targets || []).map((target) => ({
              value: target.name,
              label: target.name,
              detail: `Container port ${target.port}`,
            }))}
            placeholder="No routed service available"
            hint="Traffic for this path follows this service across promotions and rollbacks."
            disabled={!selectedEnvironment?.route_targets?.length}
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
          <SelectField
            label="TLS policy"
            value={form.tls_mode}
            onChange={(value) => setForm({ ...form, tls_mode: value })}
            options={[
              { value: "acme", label: "Automatic ACME", detail: "Nginx UI issues and renews the certificate" },
              { value: "existing", label: "Existing certificate", detail: "Use a certificate already stored in Nginx UI" },
              { value: "none", label: "HTTP only", detail: "No certificate or HTTPS redirect" },
            ]}
          />
          {form.tls_mode === "existing" && (
            <Input
              label="Nginx UI certificate ID"
              inputMode="numeric"
              value={form.certificate_ref}
              onChange={(e) =>
                setForm({ ...form, certificate_ref: e.target.value })
              }
              hint="Use the numeric ID shown on the certificate detail page."
            />
          )}
          {!bootstrap?.demo_mode && open && <RoutePreflight
            key={`${form.environment_id}:${form.domain}:${form.tls_mode}`}
            environmentId={form.environment_id} domain={form.domain} tlsMode={form.tls_mode} />}
          <div>
            <p className="mb-2 text-sm font-medium">Access policy</p>
            <div className="grid grid-cols-2 gap-2">
              {[
                ["public", "Public"],
                ["voidauth", "VoidAuth"],
              ].map(([value, label]) => (
                <label
                  key={value}
                  className={`flex min-h-11 cursor-pointer items-center justify-between rounded-[var(--radius-sm)] border px-3 text-sm focus-within:ring-2 focus-within:ring-accent ${form.protection_mode === value ? "border-accent bg-accent-soft" : ""}`}
                >
                  <input
                    className="sr-only"
                    type="radio"
                    name="route-access-policy"
                    value={value}
                    checked={form.protection_mode === value}
                    onChange={() => setForm({ ...form, protection_mode: value })}
                  />
                  {label}
                  {form.protection_mode === value && (
                    <Check className="size-4" />
                  )}
                </label>
              ))}
            </div>
            {form.protection_mode === "voidauth" && (
              <div className="mt-3 grid gap-3 rounded-[var(--radius-md)] border bg-warning-soft p-4" role="status">
                <div className="flex gap-3">
                  <AlertTriangle className="mt-0.5 size-4 shrink-0 text-warning" aria-hidden="true" />
                  <div>
                    <p className="text-sm font-semibold">This route will remain blocked</p>
                    <p className="mt-1 text-xs leading-5 text-muted">
                      DEPLj records the requested policy but will not write or activate a VoidAuth rule without a verified machine credential contract.
                    </p>
                  </div>
                </div>
                <Input
                  label="Allowed VoidAuth groups"
                  placeholder="platform, security"
                  value={form.allowed_groups_text}
                  onChange={(event) => setForm({ ...form, allowed_groups_text: event.target.value })}
                  hint="Comma-separated group names. Leave blank only when the manual rule should not restrict by group."
                />
              </div>
            )}
          </div>
          {save.error && <ErrorState error={save.error} />}
        </div>
      </Dialog>
    </div>
  );
}

function ManagedRouteCard({ route, focused = false, publicDemo }) {
  const client = useQueryClient();
  const [preview, setPreview] = useState(null);
  const [confirmDelete, setConfirmDelete] = useState(false);
  const previewRoute = useMutation({
    mutationFn: () => api(`/routes/${route.id}/preview`, { method: "POST" }),
    onSuccess: (data) => setPreview(data),
  });
  const reconcile = useMutation({
    mutationFn: () => api(`/routes/${route.id}/reconcile`, { method: "POST" }),
    onSuccess: () => client.invalidateQueries({ queryKey: ["routes"] }),
  });
  const remove = useMutation({
    mutationFn: () => api(`/routes/${route.id}`, { method: "DELETE" }),
    onSuccess: () => {
      setConfirmDelete(false);
      client.invalidateQueries({ queryKey: ["routes"] });
      client.invalidateQueries({ queryKey: ["diagnostics"] });
      client.invalidateQueries({ queryKey: ["issues"] });
    },
  });
  const observedPhase = route.observed_state?.status?.phase || route.observed_state?.phase;
  const observedMessage = route.observed_state?.message;
  const manualAction = route.manual_action || {
    target: `${route.domain}${route.path}`,
    groups: route.allowed_groups || [],
    steps: [
      "Create or update the matching ProxyAuth rule in VoidAuth.",
      "Apply the requested group policy and connect the rule to the Nginx route.",
      "Verify an anonymous request is challenged and an allowed user reaches the upstream.",
    ],
    verification: "DEPLj keeps this route blocked until a supported machine-authentication contract can verify the result.",
  };
  const manual = route.status === "manual_action_required" || route.protection_mode === "voidauth";
  const tlsLabel = route.tls_mode === "none" ? "HTTP only" : `${titleCase(route.tls_mode)} TLS`;
  return (
    <Card id={`route-${route.id}`} tabIndex={focused ? -1 : undefined} aria-current={focused ? "true" : undefined} className={`grid gap-4 lg:grid-cols-[auto_minmax(0,1fr)_auto] lg:items-start ${focused ? "ring-2 ring-accent ring-offset-2 ring-offset-background" : ""}`}>
      <span className="grid size-10 place-items-center rounded-[var(--radius-sm)] bg-surface-muted">
        <RouteIcon className="size-4" aria-hidden="true" />
      </span>
      <div className="min-w-0">
        <div className="flex flex-wrap items-center gap-2">
          <p className="break-all font-mono text-sm font-semibold">
            {route.domain}{route.path}
          </p>
          <Status value={route.status} />
        </div>
        <p className="mt-2 text-xs leading-5 text-muted">
          {route.project_name} · {route.environment_name} · {route.service_name || "Unassigned service"} · {tlsLabel} · {route.protection_mode === "voidauth" ? "VoidAuth protected" : "Public"}
        </p>
        {observedPhase && (
          <p className="mt-2 text-xs leading-5 text-muted">
            Observed by Nginx UI: <span className="font-medium text-foreground">{observedPhase}</span>
            {observedMessage ? ` · ${observedMessage}` : ""}
          </p>
        )}
        {manual && (
          <div className="mt-4 rounded-[var(--radius-md)] border bg-warning-soft p-4" role="status" aria-label="VoidAuth action required">
            <div className="flex gap-3">
              <AlertTriangle className="mt-0.5 size-4 shrink-0 text-warning" aria-hidden="true" />
              <div className="min-w-0 flex-1">
                <p className="text-sm font-semibold">Traffic remains blocked</p>
                <p className="mt-1 break-all font-mono text-xs text-foreground">{manualAction.target}</p>
                <p className="mt-2 text-xs leading-5 text-muted">
                  Groups: {manualAction.groups?.length ? manualAction.groups.join(", ") : "No group restriction requested"}
                </p>
              </div>
            </div>
            <ol className="mt-4 grid gap-2 border-t pt-4 text-xs leading-5 text-muted">
              {manualAction.steps.map((step, index) => (
                <li key={step} className="grid grid-cols-[1.5rem_minmax(0,1fr)] gap-2">
                  <span className="grid size-6 place-items-center rounded-full bg-surface font-mono font-semibold text-foreground" aria-hidden="true">{index + 1}</span>
                  <span>{step}</span>
                </li>
              ))}
            </ol>
            <p className="mt-3 text-xs leading-5 text-warning">{manualAction.verification}</p>
          </div>
        )}
        {(previewRoute.error || reconcile.error) && (
          <div className="mt-3"><ErrorState error={previewRoute.error || reconcile.error} /></div>
        )}
        <details className="mt-3 rounded-[var(--radius-sm)] border bg-surface-inset px-3 py-2 text-xs">
          <summary className="cursor-pointer font-medium">Desired and observed state</summary>
          <div className="mt-3 grid gap-3 xl:grid-cols-2">
            <pre className="scroll-cue overflow-x-auto rounded-[var(--radius-sm)] bg-surface p-3 font-mono leading-5 text-muted">{JSON.stringify(route.desired_state, null, 2)}</pre>
            <pre className="scroll-cue overflow-x-auto rounded-[var(--radius-sm)] bg-surface p-3 font-mono leading-5 text-muted">{JSON.stringify(route.observed_state, null, 2)}</pre>
          </div>
        </details>
      </div>
      {!publicDemo && (
        <div className="flex flex-wrap gap-2 lg:justify-end">
          <Button variant="secondary" size="sm" disabled={manual} loading={previewRoute.isPending} onClick={() => previewRoute.mutate()}>
            <FileSearch className="size-4" aria-hidden="true" />Preview
          </Button>
          <Button size="sm" disabled={manual} loading={reconcile.isPending} onClick={() => reconcile.mutate()}>
            <RefreshCw className="size-4" aria-hidden="true" />Reconcile
          </Button>
          {!manual && <a
            className="inline-flex min-h-[var(--control-sm)] items-center justify-center rounded-[var(--radius-sm)] border border-border-strong bg-surface-raised px-3 text-xs font-semibold hover:bg-surface-muted"
            href={`${route.tls_mode === "none" ? "http" : "https"}://${route.domain}${route.path}`}
            target="_blank"
            rel="noreferrer"
            aria-label={`Open ${route.domain}`}
          >
            <ExternalLink className="size-4" aria-hidden="true" />
          </a>}
          <Button variant="danger" size="sm" onClick={() => setConfirmDelete(true)}>
            <Trash2 className="size-4" aria-hidden="true" />Remove
          </Button>
        </div>
      )}
      <Dialog
        open={Boolean(preview)}
        onClose={() => setPreview(null)}
        title="Nginx configuration preview"
        description="Dry-run output from Nginx UI. No traffic or managed files were changed."
        size="lg"
        actions={<Button variant="secondary" onClick={() => setPreview(null)}>Close preview</Button>}
      >
        <pre className="scroll-cue max-h-[60vh] overflow-auto rounded-[var(--radius-md)] border bg-surface-inset p-4 font-mono text-xs leading-5 text-muted">{JSON.stringify(preview, null, 2)}</pre>
      </Dialog>
      <Dialog
        open={confirmDelete}
        onClose={() => setConfirmDelete(false)}
        title="Remove managed route"
        description={`Remove ${route.domain}${route.path} from DEPLj. Any owned Nginx UI ingress is reconciled before the desired route is deleted.`}
        destructive
        actions={
          <>
            <Button variant="secondary" onClick={() => setConfirmDelete(false)}>Keep route</Button>
            <Button variant="danger" loading={remove.isPending} onClick={() => remove.mutate()}>
              <Trash2 className="size-4" aria-hidden="true" />Remove managed route
            </Button>
          </>
        }
      >
        <p className="text-sm leading-6 text-muted">
          This removes the route policy from the control plane. It does not delete the application or its deployment.
        </p>
        {remove.error && <div className="mt-4"><ErrorState error={remove.error} /></div>}
      </Dialog>
    </Card>
  );
}

export function ActivityPage() {
  const [searchParams] = useSearchParams();
  const focusedJobId = searchParams.get("focus");
  const jobs = useQuery({
    queryKey: ["jobs"],
    queryFn: queries.jobs,
    refetchInterval: 5000,
  });
  useEffect(() => {
    if (!focusedJobId || !jobs.data) return;
    const target = document.getElementById(`job-${focusedJobId}`);
    target?.scrollIntoView({ block: "center", behavior: "smooth" });
    target?.focus({ preventScroll: true });
  }, [focusedJobId, jobs.data]);
  if (jobs.isLoading) return <LoadingState />;
  if (jobs.error) return <ErrorState error={jobs.error} />;
  const operationalJobs = jobs.data.items.filter((job) => job.status !== "succeeded");
  const focusedJob = jobs.data.items.find((job) => job.id === focusedJobId);
  const prioritizedJobs = focusedJob
    ? [focusedJob, ...operationalJobs.filter((job) => job.id !== focusedJob.id)]
    : operationalJobs;
  const visibleJobs = prioritizedJobs.slice(0, 8);
  return (
    <div>
      <Header
        eyebrow="Mutation ledger"
        title="Activity"
        description="Security-relevant control-plane changes are append-only and identify their actor, target, and outcome."
      />
      <section className="mt-6" aria-labelledby="durable-work-heading">
        <div className="mb-3 flex items-end justify-between gap-4">
          <div><p className="font-mono text-[0.6875rem] font-semibold uppercase tracking-[0.12em] text-muted">Recovery queue</p><h2 id="durable-work-heading" className="mt-1 text-xl font-semibold">Durable work</h2></div>
          <span className="text-xs text-muted">{operationalJobs.length} need attention</span>
        </div>
        {visibleJobs.length ? <div className="grid gap-3">{visibleJobs.map((job) => {
          const focused = job.id === focusedJobId;
          return <Card key={job.id} id={`job-${job.id}`} tabIndex={focused ? -1 : undefined} aria-current={focused ? "true" : undefined} className={`grid gap-3 p-4 sm:grid-cols-[minmax(0,1fr)_auto] sm:items-start ${focused ? "ring-2 ring-accent ring-offset-2 ring-offset-background" : ""}`}>
            <div className="min-w-0"><div className="flex flex-wrap items-center gap-2"><p className="font-mono text-sm font-semibold">{job.job_type}</p><Status value={job.status} /></div><p className="mt-2 text-xs text-muted">Attempt {job.attempts} of {job.max_attempts} · updated {formatTime(job.updated_at)}</p>{job.error_message && <p className="mt-2 text-sm leading-6 text-danger">{job.error_message}</p>}</div>
            <p className="font-mono text-[0.6875rem] text-muted">{job.id.slice(0, 12)}</p>
          </Card>;
        })}</div> : <EmptyState icon={Check} title="No durable work needs attention" description="Failed, retrying, and running jobs appear here with their latest failure context." />}
      </section>
      <AuditLog />
    </div>
  );
}

function AuditLog() {
  const [cursors, setCursors] = useState([null]);
  const before = cursors.at(-1);
  const audit = useQuery({
    queryKey: ["audit", before],
    queryFn: () => queries.audit(before),
    placeholderData: keepPreviousData,
    refetchInterval: before === null ? 10000 : false,
  });
  const [search, setSearch] = useState("");
  const [outcome, setOutcome] = useState("");
  const events = audit.data?.items || [];
  const nextBefore = audit.data?.next_before;
  const needle = search.trim().toLowerCase();
  const outcomes = [...new Set(events.map((event) => event.outcome).concat(outcome))].filter(Boolean).sort();
  const visibleEvents = events.filter((event) => {
    if (outcome && event.outcome !== outcome) return false;
    return !needle || [event.action, event.target_type, event.target_id, event.actor_type, event.actor_id]
      .some((value) => value?.toLowerCase().includes(needle));
  });

  function clearFilters() {
    setSearch("");
    setOutcome("");
  }

  return (
    <section className="mt-8" aria-labelledby="audit-log-heading">
      <div className="flex flex-wrap items-center justify-between gap-3">
        <h2 id="audit-log-heading" className="text-xl font-semibold">Audit log</h2>
        {(before || nextBefore) && <div role="group" aria-label="Audit history pages" className="flex items-center gap-2">
          <Button size="sm" variant="secondary" disabled={!before || audit.isPlaceholderData} onClick={() => setCursors((pages) => pages.slice(0, -1))}>Newer</Button>
          <span className="text-xs text-muted" aria-live="polite">Page {cursors.length}</span>
          <Button size="sm" variant="secondary" disabled={!nextBefore || audit.isPlaceholderData} onClick={() => setCursors((pages) => [...pages, nextBefore])}>Older</Button>
        </div>}
      </div>
      <div className="mt-3 flex flex-wrap items-end gap-3">
        <div className="min-w-0 flex-1 basis-56">
          <Input label="Search audit events" type="search" value={search} onChange={(event) => setSearch(event.target.value)} placeholder="Action, target, or actor" />
        </div>
        <div className="w-full sm:w-48">
          <SelectField label="Outcome" value={outcome} onChange={setOutcome} options={[
            { value: "", label: "All outcomes" },
            ...outcomes.map((value) => ({ value, label: titleCase(value) })),
          ]} />
        </div>
        <Button variant="ghost" onClick={clearFilters} disabled={!search && !outcome}>Clear filters</Button>
      </div>
      <p className="my-3 text-xs text-muted" role="status">{audit.isLoading || audit.isPlaceholderData ? "Loading audit events" : audit.data ? `${visibleEvents.length} of ${events.length} ${before ? "events on this page" : "recent events"}` : ""}</p>
      {audit.error ? <ErrorState error={audit.error} retry={audit.refetch} /> : audit.isLoading || audit.isPlaceholderData ? <LoadingState label="Reading audit history" /> : visibleEvents.length ? <div className="overflow-hidden rounded-[var(--radius-lg)] border">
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
              {visibleEvents.map((event) => (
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
      </div> : <EmptyState icon={FileSearch} title={events.length ? "No matching audit events" : "No audit events on this page"} description={events.length ? "Change or clear the filters, or check another page." : "Account and deployment changes appear in the audit log as they happen."} />}
    </section>
  );
}

export function SettingsPage() {
  const client = useQueryClient();
  const { bootstrap } = useAuth();
  const [boundaryDraft, setBoundaryDraft] = useState(null);
  const diagnostics = useQuery({
    queryKey: ["diagnostics"],
    queryFn: queries.diagnostics,
    refetchInterval: 30000,
  });
  const backup = useMutation({
    mutationFn: () => downloadApi("/backups/database", "deplj-control-plane.db"),
    onSuccess: () => client.invalidateQueries({ queryKey: ["diagnostics"] }),
  });
  const storedBoundary = diagnostics.data?.security_boundary?.attestations;
  const boundaryForm = boundaryDraft || storedBoundary || {
    tls_proxy_restricted: false,
    managed_ports_firewalled: false,
    docker_authority_restricted: false,
    docker_config_protected: false,
  };
  const saveBoundary = useMutation({
    mutationFn: () => api("/security-boundary", { method: "PUT", body: boundaryForm }),
    onSuccess: () => {
      setBoundaryDraft(null);
      client.invalidateQueries({ queryKey: ["diagnostics"] });
    },
  });
  if (diagnostics.isLoading) return <LoadingState />;
  if (diagnostics.error)
    return <ErrorState error={diagnostics.error} retry={diagnostics.refetch} />;
  const data = diagnostics.data;
  const boundary = data.security_boundary || {
    ready: false,
    summary: "Host controls have not been confirmed",
    automatic: [{ id: "public-url-tls", label: "Public origin uses HTTPS", ready: data.public_url?.startsWith("https://"), detail: data.public_url }],
    attestations: boundaryForm,
  };
  const boundaryControls = [
    ["tls_proxy_restricted", "TLS proxy access is restricted", "Only trusted users and networks can reach the authenticated control plane."],
    ["managed_ports_firewalled", "Managed ports are firewalled", `Only the ingress layer can reach ${data.port_range.start}-${data.port_range.end}.`],
    ["docker_authority_restricted", "Docker authority is restricted", "The socket or remote context is accessible only to the DEPLj service identity."],
    ["docker_config_protected", "Docker credentials are protected", "Context TLS keys, SSH material, and registry credentials are excluded from ordinary backups and support bundles."],
  ];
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
        eyebrow="Release operations"
        title="Readiness and recovery"
        description="DEPLj keeps release blockers explicit and gives operators a consistent control-plane snapshot without exposing the master key."
      />
      {!bootstrap?.demo_mode && <div className="mt-7 space-y-4"><DepljUpdates /><OperationalNotifications /></div>}
      <Card className="mt-7" tone={data.release_ready ? "default" : "accent"}>
        <div className="flex flex-wrap items-start justify-between gap-4">
          <div>
            <p className="font-mono text-xs font-semibold uppercase tracking-[0.12em] text-muted">Production gate</p>
            <h2 className="mt-2 text-2xl font-semibold tracking-tight">{data.release_ready ? "This installation is operationally ready" : "Resolve the required checks before release"}</h2>
            <p className="mt-2 max-w-3xl text-sm leading-6 text-muted">Optional recovery evidence improves confidence but does not replace a restore drill with the matching master key.</p>
          </div>
          <Status value={data.release_ready ? "ready" : "manual_action_required"} />
        </div>
        <div className="mt-6 grid gap-3 md:grid-cols-2 xl:grid-cols-3">
          {(data.gates || []).map((gate) => (
            <div key={gate.id} className="rounded-[var(--radius-md)] border bg-surface-raised p-4">
              <div className="flex items-center justify-between gap-3">
                <p className="text-sm font-semibold">{gate.label}</p>
                <Status value={gate.ready ? "ready" : gate.required ? "failed" : "manual_action_required"} />
              </div>
              <p className="mt-3 text-xs leading-5 text-muted">{gate.detail}</p>
              <p className="mt-3 font-mono text-[0.6875rem] uppercase tracking-[0.08em] text-muted">{gate.required ? "Required" : "Recommended evidence"}</p>
            </div>
          ))}
        </div>
      </Card>
      <Card className="mt-7" id="host-trust-boundary">
        <div className="flex flex-wrap items-start justify-between gap-4">
          <div className="max-w-3xl">
            <p className="font-mono text-xs font-semibold uppercase tracking-[0.12em] text-muted">Host authority</p>
            <h2 className="mt-2 text-xl font-semibold tracking-tight">Production trust boundary</h2>
            <p className="mt-2 text-sm leading-6 text-muted">
              DEPLj can verify its public origin, but only the operator can confirm the surrounding firewall, proxy, socket, and credential controls. Saving this declaration is audited and can be revoked at any time.
            </p>
          </div>
          <Status value={boundary.ready ? "ready" : "manual_action_required"} />
        </div>
        <div className="mt-6 grid gap-5 lg:grid-cols-[minmax(0,0.8fr)_minmax(0,1.2fr)]">
          <div className="self-start rounded-[var(--radius-md)] border bg-surface-inset p-4">
            <p className="text-sm font-semibold">Automatic evidence</p>
            <div className="mt-4 grid gap-3">
              {boundary.automatic.map((item) => (
                <div key={item.id} className="flex items-start justify-between gap-4 rounded-[var(--radius-sm)] border bg-surface-raised p-3">
                  <div className="min-w-0">
                    <p className="text-xs font-semibold">{item.label}</p>
                    <p className="mt-1 break-all font-mono text-[0.6875rem] leading-5 text-muted">{item.detail}</p>
                  </div>
                  <Status value={item.ready ? "ready" : "failed"} />
                </div>
              ))}
            </div>
          </div>
          <div>
            <p className="text-sm font-semibold">Operator confirmations</p>
            <div className="mt-4 grid gap-3">
              {boundaryControls.map(([name, label, detail]) => (
                <label key={name} className="flex min-h-11 cursor-pointer items-start gap-3 rounded-[var(--radius-md)] border bg-surface-raised p-4 hover:border-border-strong">
                  <input
                    className="size-6 shrink-0 accent-[var(--color-accent)]"
                    type="checkbox"
                    checked={Boolean(boundaryForm[name])}
                    onChange={(event) => setBoundaryDraft({ ...boundaryForm, [name]: event.target.checked })}
                  />
                  <span>
                    <span className="block text-sm font-semibold">{label}</span>
                    <span className="mt-1 block text-xs leading-5 text-muted">{detail}</span>
                  </span>
                </label>
              ))}
            </div>
            <div className="mt-4 flex flex-wrap items-center justify-between gap-3">
              <p className="text-xs leading-5 text-muted">
                {boundary.confirmed_at ? `Last saved by ${boundary.confirmed_by || "an operator"} · ${formatTime(boundary.confirmed_at)}` : "No operator declaration has been saved."}
              </p>
              <Button loading={saveBoundary.isPending} onClick={() => saveBoundary.mutate()}>
                <ShieldCheck className="size-4" aria-hidden="true" />Save boundary declaration
              </Button>
            </div>
            {saveBoundary.error && <div className="mt-4"><ErrorState error={saveBoundary.error} /></div>}
          </div>
        </div>
      </Card>
      <div className="mt-7 grid gap-5 lg:grid-cols-[1.4fr_1fr]">
        <Card>
          <div className="flex flex-wrap items-start justify-between gap-3">
            <div className="min-w-0">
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
                className="flex min-w-0 items-center justify-between gap-4 py-4"
              >
                <div className="flex min-w-0 items-center gap-3">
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
                  <div className="min-w-0">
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
        <div className="grid min-w-0 content-start gap-5">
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
            <Button className="mt-5 w-full" loading={backup.isPending} onClick={() => backup.mutate()}>
              <Download className="size-4" aria-hidden="true" />Download database snapshot
            </Button>
            {data.last_database_snapshot && <p className="mt-3 text-xs leading-5 text-muted">Last generated {formatTime(data.last_database_snapshot)}</p>}
            {backup.error && <div className="mt-3"><ErrorState error={backup.error} /></div>}
            <a className="mt-3 inline-flex min-h-9 items-center text-sm font-semibold text-accent-strong hover:underline"
              href="https://github.com/archways404/DEPLj/blob/main/docs/control-plane-recovery.md"
              target="_blank" rel="noreferrer">Set up encrypted recovery backups</a>
            <p className="mt-3 text-xs leading-5 text-warning">The snapshot contains encrypted credentials. Store it securely and back up the exact master key separately.</p>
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
