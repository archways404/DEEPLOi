import { EnvironmentPromotion } from '../components/environment-promotion'
import { DeploymentFreezeDialog } from "../components/deployment-freeze";
import { ReleaseComparison } from "../components/release-comparison";
import { BranchPreviewEnvironments } from "../components/branch-preview-environments";
import { GitHubPushHistory } from "../components/github-push-history";
import { GitHubRepositoryPicker } from "../components/github-repository-picker";
import { useCallback, useState } from "react";
import { useMutation, useQuery, useQueryClient } from "@tanstack/react-query";
import { useNavigate, useOutletContext, useParams, useSearchParams, Link } from "react-router";
import { DockerVariableImportDialog } from "../components/docker-variable-import";
import { ScopedVariables } from "../components/scoped-variables";
import {
  AlertTriangle,
  ArrowLeft,
  ArrowRight,
  Ban,
  Box,
  Boxes,
  Check,
  CheckCircle2,
  CircleDashed,
  CloudCog,
  Clock3,
  Code2,
  Container,
  FileCode2,
  GitBranch,
  GitCommit,
  KeyRound,
  Package,
  Plus,
  Rocket,
  RotateCcw,
  Server,
  Settings2,
  ShieldCheck,
  TerminalSquare,
  Trash2,
  XCircle,
} from "lucide-react";
import { CheckGateReview } from "../components/checkgate-review";
import { CheckGateLink, EnvironmentCheckGateDialog } from "../components/environment-checkgate";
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
  Textarea,
} from "../components/ui";
import { formatTime, shortSha, titleCase } from "../lib/utils";
import { useAuth } from "../app/providers";
import { ProjectXray } from "../components/project-xray";
import { SmokeCheckResult, SmokeCheckSettings } from "../components/deployment-smoke-check";
import { LiveTerminal } from "../components/live-terminal";
import { releaseTerminalEntries } from "../lib/release-terminal";
import { AssignedProjectsPage, ProjectGroupCard, ProjectGroupForm } from "./project-groups";

export function ProjectsPage() {
  return useAuth().user?.role === 'member' ? <AssignedProjectsPage /> : <OwnerProjectsPage />
}

function OwnerProjectsPage() {
  const auth = useAuth();
  const demoMode = Boolean(auth.bootstrap?.demo_mode);
  const navigate = useNavigate();
  const [params, setParams] = useSearchParams();
  const query = useQuery({ queryKey: ["projects"], queryFn: queries.projects });
  const groups = useQuery({ queryKey: ["project-groups"], queryFn: queries.projectGroups });
  const close = useCallback(() => setParams((current) => {
    const next = new URLSearchParams(current);
    next.delete("create");
    return next;
  }, { replace: true }), [setParams]);
  if (query.isLoading || groups.isLoading) return <LoadingState label="Loading projects" />;
  if (query.error || groups.error) return <ErrorState error={query.error || groups.error} retry={() => { query.refetch(); groups.refetch(); }} />;
  const ungrouped = query.data.items.filter((source) => !source.group_id);
  const createOpen = !demoMode && params.get("create") === "true";
  return <div className="space-y-6">
    <header className="flex flex-wrap items-center justify-between gap-4">
      <h1 className="text-4xl font-semibold tracking-tight">Projects</h1>
      {!demoMode && <div className="flex flex-wrap gap-2">
        <Link to="/projects/import" className="inline-flex min-h-10 items-center rounded-[var(--radius-sm)] border px-4 text-sm font-semibold hover:bg-surface-raised">Import source</Link>
        <Button onClick={() => setParams({ create: "true" })}><Plus className="size-4" aria-hidden="true" />Create project</Button>
      </div>}
    </header>
    {groups.data.items.length > 0 && <div className="grid gap-3 sm:grid-cols-2 xl:grid-cols-3">
      {groups.data.items.map((project) => <ProjectGroupCard key={project.id} project={project} />)}
    </div>}
    {ungrouped.length > 0 && <section aria-labelledby="ungrouped-sources" className="space-y-3">
      <h2 id="ungrouped-sources" className="text-lg font-semibold">Ungrouped sources</h2>
      <div className="divide-y rounded-[var(--radius-lg)] border bg-surface">
        {ungrouped.map((source) => <Link key={source.id} to={`/projects/${source.id}`} className="group flex items-center justify-between gap-4 px-4 py-3 hover:bg-surface-raised">
          <div className="min-w-0">
            <p className="break-words font-semibold group-hover:text-accent-strong">{source.name}</p>
            <p className="mt-1 break-all text-xs text-muted">{source.repository.provider === "oci" ? source.source_strategy?.image : `${source.repository.owner}/${source.repository.name}`}</p>
          </div>
          <Status value={source.last_release_status || source.status} />
        </Link>)}
      </div>
    </section>}
    {!groups.data.items.length && !ungrouped.length && <EmptyState icon={Box} title="No projects yet" description="Create a project to group its repositories, environments, and releases." />}
    {createOpen && <ProjectGroupForm onClose={close} onSaved={(id) => navigate(`/projects/groups/${id}`)} />}
  </div>;
}

const strategyOptions = [
  {
    value: "kubernetes",
    label: "Kubernetes",
    detail: "Review deplj.yaml from a GitHub branch and deploy to a connected cluster.",
    icon: CloudCog,
  },
  {
    value: "image",
    label: "Container image",
    detail: "Pull a digest-pinned OCI image without rebuilding it.",
    icon: Package,
  },
  {
    value: "dockerfile",
    label: "Dockerfile",
    detail: "Build a repository Dockerfile and run one HTTP service.",
    icon: Container,
  },
  {
    value: "compose",
    label: "Compose",
    detail: "Normalize a Compose model and route selected services only.",
    icon: Boxes,
  },
  {
    value: "command",
    label: "Command",
    detail: "Generate an inspectable multi-stage container definition.",
    icon: Code2,
  },
];

const sampleImage = "docker.io/nginxinc/nginx-unprivileged@sha256:b5047b9b76845eac124358373c6852377c52e4b05834a47647e955dd91cb8f1e";
const samplePort = 8080;

export function ImportProjectPage({ sampleFlow = false }) {
  const { bootstrap } = useAuth();
  const publicDemo = Boolean(bootstrap?.public_demo);
  const navigate = useNavigate();
  const [searchParams] = useSearchParams();
  const guided = sampleFlow || (!publicDemo && searchParams.get("guide") === "true");
  const requestedStrategy = searchParams.get("strategy");
  const groupId = sampleFlow ? null : searchParams.get("group");
  const group = useQuery({ queryKey: ["project-groups", groupId], queryFn: () => queries.projectGroup(groupId), enabled: Boolean(groupId) });
  const client = useQueryClient();
  const [step, setStep] = useState(sampleFlow ? 4 : 1);
  const [simulation, setSimulation] = useState(null);
  const [form, setForm] = useState({
    name: sampleFlow ? "Nginx sample" : "",
    slug: sampleFlow ? "nginx-sample" : "",
    owner: "",
    repository: "",
    clone_url: "",
    default_branch: "main",
    strategy: sampleFlow ? "image" : strategyOptions.find((option) => option.value === requestedStrategy)?.value || "dockerfile",
    image: sampleFlow ? sampleImage : "",
    dockerfile: "Dockerfile",
    context: ".",
    runtime_port: sampleFlow ? String(samplePort) : "3000",
    compose_file: "compose.yaml",
    compose_service: "app",
    builder_image: "node:24-alpine",
    runtime_image: "node:24-alpine",
    workdir: ".",
    build_command: "npm ci && npm run build",
    start_command: "npm start",
    environment_name: sampleFlow ? "Sample" : "Production",
    environment_slug: sampleFlow ? "sample" : "production",
    branch_pattern: "main",
    cluster_id: "",
    kubernetes_namespace: null,
    private: false,
    integration_id: "",
  });
  const [error, setError] = useState(null);
  const [grantedTarget, setGrantedTarget] = useState(null);
  const [showRepositories, setShowRepositories] = useState(false);
  const kubernetes = form.strategy === "kubernetes";
  const imageSource = form.strategy === "image";
  const sample = sampleFlow && imageSource && form.image.trim() === sampleImage && Number(form.runtime_port) === samplePort;
  const clusterQuery = useQuery({ queryKey: ["clusters"], queryFn: queries.clusters, enabled: kubernetes });
  const integrations = useQuery({ queryKey: ["integrations"], queryFn: queries.integrations, enabled: !publicDemo && !imageSource && step === 1 });
  const githubAccounts = (integrations.data?.items || []).filter((item) => item.kind === "github");
  const connected = (clusterQuery.data?.items || []).filter((cluster) => cluster.status === "connected" && (!cluster.project_group_id || cluster.project_group_id === groupId));
  const clusterId = form.cluster_id || (connected.length === 1 ? connected[0].id : "");
  const cluster = connected.find((item) => item.id === clusterId);
  const namespace = (form.kubernetes_namespace ?? `${form.slug.slice(0, 62 - form.environment_slug.length).replace(/-+$/, "")}-${form.environment_slug}`).trim();
  const grantKey = `${clusterId}:${namespace}`;
  const validNamespace = /^[a-z0-9](?:[a-z0-9-]{0,61}[a-z0-9])?$/.test(namespace)
    && !namespace.startsWith("kube-") && !["default", "deplj-system", "deplj-system-acceptance"].includes(namespace);
  const placementReady = Boolean(cluster && validNamespace && (cluster.ownership_class !== "managed" || grantedTarget === grantKey));
  const localTarget = guided && bootstrap?.local_k3s && /^deplj-k3s-[0-9a-f]{32}$/.test(cluster?.id || "");
  const prepareNamespace = useMutation({
    mutationFn: ({ clusterId, namespace }) => api(`/clusters/${encodeURIComponent(clusterId)}/local-namespace`, {
      method: "POST",
      body: { name: namespace },
    }),
  });

  function sourceSlug(name) {
    const part = (value) => value.toLowerCase().replace(/[^a-z0-9]+/g, "-").replace(/^-|-$/g, "");
    const prefix = groupId ? part(group.data?.project.name || "").slice(0, 24).replace(/-$/, "") || `project-${groupId.slice(-8)}` : "";
    return [prefix, part(name)].filter(Boolean).join("-").slice(0, 63).replace(/-$/, "");
  }
  function update(name, value) {
    const next = { ...form, [name]: value };
    if (name === "name" && (!form.slug || form.slug === sourceSlug(form.name)))
      next.slug = value.trim() ? sourceSlug(value) : "";
    if (name === "owner" || name === "repository")
      next.clone_url = `https://github.com/${next.owner}/${next.repository}.git`;
    if (name === "default_branch" && form.environment_slug === "production" && form.branch_pattern === form.default_branch)
      next.branch_pattern = value;
    if (name === "environment_name" && value.trim().toLowerCase() === "development" && form.environment_slug === "production") {
      next.environment_slug = "development";
      next.branch_pattern = "dev";
    }
    setForm(next);
  }
  function selectRepository(repository, integrationId) {
    const owner = repository.owner.login;
    setForm((current) => ({
      ...current,
      name: current.name || repository.name,
      slug: current.slug || sourceSlug(current.name || repository.name),
      owner,
      repository: repository.name,
      clone_url: `https://github.com/${owner}/${repository.name}.git`,
      default_branch: repository.default_branch,
      branch_pattern: current.branch_pattern === current.default_branch ? repository.default_branch : current.branch_pattern,
      private: repository.private,
      integration_id: integrationId,
    }));
    setError(null);
    setShowRepositories(false);
  }
  const mutation = useMutation({
    mutationFn: async () => {
      const port = Number(form.runtime_port);
      const strategies = {
        image: {
          kind: "image",
          image: form.image.trim(),
          runtime_port: port,
        },
        dockerfile: {
          kind: "dockerfile",
          context: form.context,
          dockerfile: form.dockerfile,
          target: null,
          build_args: [],
          runtime_port: port,
        },
        compose: {
          kind: "compose",
          file: form.compose_file,
          profiles: [],
          build_services: [form.compose_service],
          routed_services: [{ service: form.compose_service, port }],
        },
        command: {
          kind: "command",
          builder_image: form.builder_image,
          runtime_image: form.runtime_image,
          workdir: form.workdir,
          build_command: form.build_command,
          start_command: form.start_command,
          artifact_paths: ["."],
          runtime_port: port,
        },
      };
      return api("/projects", {
        method: "POST",
        body: {
          name: form.name,
          slug: form.slug,
          ...(groupId ? { group_id: groupId } : {}),
          repository: {
            provider: imageSource ? "oci" : "github",
            owner: imageSource ? "registry" : form.owner,
            name: imageSource ? form.image.split("@sha256:")[0] : form.repository,
            clone_url: imageSource ? `oci://${form.image.trim()}` : form.clone_url,
            default_branch: imageSource ? "digest" : form.default_branch,
            private: !imageSource && form.private,
            integration_id: !imageSource ? form.integration_id || null : null,
          },
          source_strategy: kubernetes ? null : strategies[form.strategy],
          initial_environment: {
            name: form.environment_name,
            slug: form.environment_slug,
            branch_pattern: imageSource ? "image" : form.branch_pattern,
            trigger_mode: imageSource ? "manual" : "push",
            auto_deploy: !kubernetes && !imageSource && form.environment_slug !== "production",
            approval_required: kubernetes || form.environment_slug === "production",
            ...(sample ? { health_path: "/" } : {}),
            ...(kubernetes ? { runtime_engine: "kubernetes", cluster_id: clusterId, kubernetes_namespace: namespace } : {}),
          },
        },
      });
    },
    onSuccess: (project) => {
      void client.invalidateQueries({ queryKey: ["projects"] });
      void client.invalidateQueries({ queryKey: ["project-groups"] });
      void client.invalidateQueries({ queryKey: ["dashboard"] });
      void client.invalidateQueries({ queryKey: ["environments"] });
      if (guided && project.initial_environment_id) {
        navigate(firstDeploymentPath(project.id, sample ? "releases" : "environments", project.initial_environment_id) + (sample ? "&sample=true" : ""));
      } else if (kubernetes) {
        navigate(`/clusters?plan=true&environment=${encodeURIComponent(project.initial_environment_id)}`);
      } else {
        navigate(groupId ? `/projects/${project.id}/environments` : `/projects/${project.id}`);
      }
    },
  });
  function next() {
    setError(null);
    if (
      step === 1 &&
      (!form.name || !form.slug || (form.strategy === "image"
        ? !/^.+@sha256:[a-fA-F0-9]{64}$/.test(form.image.trim())
        : !form.owner || !form.repository || !form.clone_url))
    )
      return setError(form.strategy === "image"
        ? "Enter a project name and an OCI image pinned by a full sha256 digest."
        : "Project name and repository details are required.");
    if (step === 2 && !kubernetes && (!form.runtime_port || Number(form.runtime_port) < 1 || Number(form.runtime_port) > 65535))
      return setError("Choose a valid container port.");
    if (step === 2 && form.strategy === "image" && !/^.+@sha256:[a-fA-F0-9]{64}$/.test(form.image.trim()))
      return setError("Pin the OCI image with its full sha256 digest before continuing.");
    if (step === 2 && !imageSource && (!form.owner || !form.repository || !form.clone_url)) {
      setStep(1);
      return setError("Enter the GitHub repository for this runtime.");
    }
    if (step === 3 && (!form.environment_name.trim() || !form.environment_slug.trim() || (!imageSource && !form.branch_pattern.trim())))
      return setError("Enter the environment name, slug, and branch.");
    if (step === 3 && kubernetes && !placementReady)
      return setError("Select a connected cluster and a dedicated namespace with the required access.");
    setStep((current) => current + 1);
  }
  if (groupId && group.isLoading) return <LoadingState label="Loading project" />;
  if (groupId && group.error) return <ErrorState error={group.error} retry={group.refetch} />;
  return (
    <div className="mx-auto max-w-5xl">
      <Link
        to={groupId ? `/projects/groups/${groupId}` : "/projects"}
        className="mb-6 inline-flex items-center gap-2 text-sm font-medium text-muted hover:text-foreground"
      >
        <ArrowLeft className="size-4" />
        {group.data?.project.name || "Projects"}
      </Link>
      <div className="grid gap-8 lg:grid-cols-[15rem_1fr]">
        <aside>
          <h1 className="mt-2 text-3xl font-semibold tracking-tight">
            {guided ? "Deploy your first app" : groupId ? "Add source" : "Import source"}
          </h1>
          <ol className="mt-7 grid gap-2">
            {["Source", "Runtime strategy", "Environment", "Review"].map(
              (label, index) => (
                <li
                  key={label}
                  className={`flex items-center gap-3 rounded-[var(--radius-sm)] px-3 py-2 text-sm ${step === index + 1 ? "bg-accent-soft font-semibold text-accent-strong" : step > index + 1 ? "text-foreground" : "text-muted"}`}
                >
                  <span
                    className={`grid size-6 place-items-center rounded-full border text-xs ${step > index + 1 ? "border-accent bg-accent text-canvas" : ""}`}
                  >
                    {step > index + 1 ? (
                      <Check className="size-3.5" />
                    ) : (
                      index + 1
                    )}
                  </span>
                  {label}
                </li>
              ),
            )}
          </ol>
        </aside>
        <Card className="p-6 sm:p-8">
          <div className="mb-7">
            <h2 className="text-2xl font-semibold">
              {
                [
                  form.strategy === "image" ? "Select an immutable image" : "Connect a repository",
                  "Choose a runtime",
                  "Configure the first environment",
                  "Review import",
                ][step - 1]
              }
            </h2>
          </div>
          {(error || mutation.error) && (
            <div className="mb-5">
              <ErrorState error={mutation.error || new Error(error)} />
            </div>
          )}
          {step === 1 && (
            <div className="grid gap-5 sm:grid-cols-2">
              <Input
                label={groupId ? "Source name" : "Project name"}
                value={form.name}
                onChange={(e) => update("name", e.target.value)}
                required
              />
              <Input
                label={groupId ? "Source slug" : "Project slug"}
                value={form.slug}
                onChange={(e) => update("slug", e.target.value)}
                required
                pattern="[a-z0-9-]+"
              />
              {form.strategy === "image" ? (
                <Input
                  className="sm:col-span-2"
                  label="OCI image with sha256 digest"
                  value={form.image}
                  onChange={(e) => update("image", e.target.value)}
                  placeholder="ghcr.io/acme/api@sha256:…"
                  required
                />
              ) : <>
                {!publicDemo && <div className="flex flex-wrap items-center gap-3 sm:col-span-2">
                  {githubAccounts.length > 0
                    ? <Button variant="secondary" onClick={() => setShowRepositories(true)}>Browse GitHub repositories</Button>
                    : <Link to="/integrations" target="_blank" rel="noopener" className="inline-flex min-h-10 items-center text-sm font-medium text-accent-strong underline">Connect a GitHub account (new tab)</Link>}
                </div>}
                {integrations.error && <div className="sm:col-span-2"><ErrorState error={integrations.error} retry={integrations.refetch} /></div>}
                {showRepositories && <GitHubRepositoryPicker accounts={githubAccounts} onClose={() => setShowRepositories(false)} onSelect={selectRepository} />}
                <Input label="GitHub owner" value={form.owner} onChange={(e) => update("owner", e.target.value)} required />
                <Input label="Repository" value={form.repository} onChange={(e) => update("repository", e.target.value)} required />
                <Input className="sm:col-span-2" label="HTTPS clone URL" type="url" value={form.clone_url} onChange={(e) => update("clone_url", e.target.value)} required />
                <Input label="Default branch" value={form.default_branch} onChange={(e) => update("default_branch", e.target.value)} required />
                <label className="flex min-h-11 items-center gap-3 text-sm">
                  <input type="checkbox" className="size-5" checked={form.private} onChange={(event) => update("private", event.target.checked)} />
                  Private repository
                </label>
                {(form.private || form.integration_id) && <SelectField label="GitHub connection" value={form.integration_id}
                  onChange={(value) => update("integration_id", value)}
                  options={[{ value: "", label: "No connection" }, ...githubAccounts.map(({ id, name }) => ({ value: id, label: name }))]}
                  hint="DEEPLOi uses this connection to fetch repository contents for releases." />}

              </>}
            </div>
          )}
          {step === 2 && (
            <div>
              <div
                className="grid gap-3 sm:grid-cols-3"
                role="radiogroup"
                aria-label="Source strategy"
              >
                {strategyOptions.map(({ value, label, detail, icon: Icon }) => (
                  <button
                    key={value}
                    role="radio"
                    aria-checked={form.strategy === value}
                    onClick={() => update("strategy", value)}
                    className={`rounded-[var(--radius-md)] border p-4 text-left transition hover:border-border-strong ${form.strategy === value ? "border-accent bg-accent-soft" : "bg-surface"}`}
                  >
                    <Icon className="size-5" />
                    <span className="mt-4 block text-sm font-semibold">
                      {label}
                    </span>
                    <span className="mt-1 block text-xs leading-5 text-muted">
                      {detail}
                    </span>
                  </button>
                ))}
              </div>
              {kubernetes && <p className="mt-4 text-sm text-muted">Put <code>deplj.yaml</code> at the repository root with digest-pinned images.</p>}
              <div className="mt-6 grid gap-5 sm:grid-cols-2">
                {form.strategy === "image" && (
                  <Input
                    className="sm:col-span-2"
                    label="OCI image with sha256 digest"
                    value={form.image}
                    onChange={(e) => update("image", e.target.value)}
                    placeholder="ghcr.io/acme/api@sha256:…"
                    required
                  />
                )}
                {form.strategy === "dockerfile" && (
                  <>
                    <Input
                      label="Build context"
                      value={form.context}
                      onChange={(e) => update("context", e.target.value)}
                    />
                    <Input
                      label="Dockerfile path"
                      value={form.dockerfile}
                      onChange={(e) => update("dockerfile", e.target.value)}
                    />
                  </>
                )}
                {form.strategy === "compose" && (
                  <>
                    <Input
                      label="Compose file"
                      value={form.compose_file}
                      onChange={(e) => update("compose_file", e.target.value)}
                    />
                    <Input
                      label="Routed service"
                      value={form.compose_service}
                      onChange={(e) =>
                        update("compose_service", e.target.value)
                      }
                    />
                  </>
                )}
                {form.strategy === "command" && (
                  <>
                    <Input
                      label="Builder image"
                      value={form.builder_image}
                      onChange={(e) => update("builder_image", e.target.value)}
                    />
                    <Input
                      label="Runtime image"
                      value={form.runtime_image}
                      onChange={(e) => update("runtime_image", e.target.value)}
                    />
                    <Input
                      label="Working directory"
                      value={form.workdir}
                      onChange={(e) => update("workdir", e.target.value)}
                    />
                    <Input
                      label="Container port"
                      type="number"
                      value={form.runtime_port}
                      onChange={(e) => update("runtime_port", e.target.value)}
                    />
                    <Textarea
                      label="Build command"
                      value={form.build_command}
                      onChange={(e) => update("build_command", e.target.value)}
                    />
                    <Textarea
                      label="Start command"
                      value={form.start_command}
                      onChange={(e) => update("start_command", e.target.value)}
                    />
                  </>
                )}
                {form.strategy !== "command" && (
                  <Input
                    label="Container port"
                    type="number"
                    value={form.runtime_port}
                    onChange={(e) => update("runtime_port", e.target.value)}
                  />
                )}
              </div>
            </div>
          )}
          {step === 3 && (
            <div className="grid gap-5 sm:grid-cols-2">
              <Input
                label="Environment name"
                value={form.environment_name}
                onChange={(e) => update("environment_name", e.target.value)}
              />
              <Input
                label="Environment slug"
                value={form.environment_slug}
                onChange={(e) => update("environment_slug", e.target.value)}
              />
              {form.strategy !== "image" && <Input label="Branch" value={form.branch_pattern} onChange={(e) => update("branch_pattern", e.target.value)} />}
              {kubernetes && <div className="grid gap-4 sm:col-span-2 sm:grid-cols-2">
                <SelectField label="Kubernetes cluster" value={clusterId} onChange={(value) => update("cluster_id", value)}
                  options={connected.map((item) => ({ value: item.id, label: item.name }))} />
                <Input label="Dedicated namespace" value={namespace} onChange={(event) => update("kubernetes_namespace", event.target.value)}
                  maxLength={63} hint={cluster?.ownership_class === "managed" ? "Review the managed grant below." : "Use an existing namespace dedicated to this environment."} />
                {localTarget && <div className="space-y-2 sm:col-span-2">
                  <Button variant="secondary" disabled={!validNamespace} loading={prepareNamespace.isPending}
                    onClick={() => prepareNamespace.mutate({ clusterId, namespace })}>Prepare namespace on Local k3s</Button>
                  {prepareNamespace.data?.name === namespace && prepareNamespace.variables?.clusterId === clusterId &&
                    <p className="text-sm text-success" role="status">Namespace {namespace} is ready.</p>}
                  {prepareNamespace.error && <ErrorState error={prepareNamespace.error} />}
                </div>}

                {clusterQuery.error && <ErrorState error={clusterQuery.error} retry={clusterQuery.refetch} />}
                {!clusterQuery.isPending && !connected.length && <div className="flex flex-wrap items-center gap-3 sm:col-span-2">
                  <Link to="/clusters?connect=true" target="_blank" rel="noopener" className="inline-flex min-h-9 items-center text-sm font-semibold text-accent">Connect or test a cluster</Link>
                  <Button variant="secondary" size="sm" loading={clusterQuery.isFetching} onClick={() => clusterQuery.refetch()}>Refresh clusters</Button>
                </div>}
                {cluster?.ownership_class === "managed" && validNamespace && <div className="sm:col-span-2"><NamespaceGrantReview key={grantKey} clusterId={clusterId} namespace={namespace}
                  onReady={(ready) => setGrantedTarget(ready ? grantKey : null)} /></div>}
              </div>}

              <div className="rounded-[var(--radius-md)] border bg-surface-muted p-4 text-sm">
                <p className="font-semibold">Promotion policy</p>
                <p className="mt-2 leading-6 text-muted">
                  {kubernetes ? "Review and apply each Kubernetes deployment from the planner." : form.strategy === "image"
                    ? "Each image digest creates a verified candidate and waits for approval before traffic switches."
                    : "Production creates a verified candidate and waits for approval. Other environment names switch automatically after health checks."}
                </p>
              </div>
            </div>
          )}
          {step === 4 && (
            <div className="space-y-5">
              <div className="grid gap-4 sm:grid-cols-2">
                <Review
                  label={form.strategy === "image" ? "OCI source" : "Repository"}
                  value={form.strategy === "image" ? form.image : `${form.owner}/${form.repository}`}
                  icon={form.strategy === "image" ? Package : GitBranch}
                />
                <Review
                  label="Source strategy"
                  value={kubernetes ? "Kubernetes manifest" : titleCase(form.strategy)}
                  icon={FileCode2}
                />
                <Review
                  label="Environment"
                  value={imageSource ? form.environment_name : `${form.environment_name} from ${form.branch_pattern}`}
                  icon={Settings2}
                />
                {kubernetes ? <>
                  <Review label="Kubernetes cluster" value={cluster?.name} icon={CloudCog} />
                  <Review label="Manifest namespace" value={namespace} icon={Boxes} />
                  <Review label="Manifest application name" value={form.slug} icon={FileCode2} />
                </> : <Review label="Container port" value={form.runtime_port} icon={NetworkIcon} />}
                {sample && <Review label="Readiness path" value="/" icon={CheckCircle2} />}
              </div>
              {sample && <p className="text-sm text-muted">{publicDemo
                ? "This walkthrough simulates the readiness check and promotion in this tab."
                : "DEEPLOi will check the sample on the local Docker host before you promote it."}</p>}
              {simulation && <p role="status" className="text-sm font-semibold text-success">{simulation === "ready"
                ? "Simulated readiness check passed." : "Simulated deployment is active. Nginx served its welcome page."}</p>}
            </div>
          )}
          <div className="mt-8 flex flex-wrap justify-between gap-3">
            {publicDemo && sampleFlow ? <Link to="/dashboard" className={guideLink}>Back to Overview</Link> : <Button
              variant="secondary"
              disabled={step === 1 || mutation.isPending}
              onClick={() => setStep((current) => current - 1)}
            >
              Back
            </Button>}
            {step < 4 ? (
              <Button onClick={next}>
                Continue <ArrowRight className="size-4" />
              </Button>
            ) : publicDemo && sampleFlow ? (
              <Button onClick={() => setSimulation(simulation === "ready" ? "active" : "ready")}>
                {simulation === "ready" ? "Simulate promotion" : simulation === "active" ? "Run simulation again" : "Simulate readiness check"}
              </Button>
            ) : (
              <Button
                loading={mutation.isPending}
                disabled={kubernetes && !placementReady}
                onClick={() => mutation.mutate()}
              >
                {sample ? "Import sample app" : "Import source"}
              </Button>
            )}
          </div>
        </Card>
      </div>
    </div>
  );
}

function NetworkIcon(props) {
  return <Rocket {...props} />;
}
function Review({ label, value, icon: Icon }) {
  return (
    <div className="min-w-0 rounded-[var(--radius-md)] border bg-surface-muted p-4">
      <Icon className="size-4 text-muted" />
      <p className="mt-4 text-xs font-semibold uppercase tracking-[0.1em] text-muted">
        {label}
      </p>
      <p className="mt-1 wrap-anywhere text-sm font-semibold">{value}</p>
    </div>
  );
}

export function ProjectOverviewPage({ settings = false }) {
  const { project } = useOutletContext();
  if (settings) return <ProjectSettings project={project} />;
  return <ProjectXray project={project} />;
}

function ProjectSettings({ project }) {
  const client = useQueryClient();
  const navigate = useNavigate();
  const github = project.repository.provider === "github";
  const integrations = useQuery({ queryKey: ["integrations"], queryFn: queries.integrations, enabled: github });
  const [open, setOpen] = useState(false);
  const [form, setForm] = useState({
    name: project.name,
    slug: project.slug,
    description: project.description || "",
    owner: project.repository.owner,
    repository: project.repository.name,
    clone_url: project.repository.clone_url,
    default_branch: project.repository.default_branch || "main",
    private: Boolean(project.repository.private),
    integration_id: project.repository.integration_id || "",
  });
  const save = useMutation({
    mutationFn: () =>
      api(`/projects/${project.id}`, {
        method: "PUT",
        body: {
          name: form.name,
          slug: form.slug,
          description: form.description,
          repository: {
            provider: project.repository.provider || "github",
            owner: form.owner,
            name: form.repository,
            clone_url: form.clone_url,
            default_branch: form.default_branch,
            private: form.private,
            integration_id: form.integration_id || null,
          },
          source_strategy: project.source_strategy,
        },
      }),
    onSuccess: () =>
      client.invalidateQueries({ queryKey: ["project", project.id] }),
  });
  const cleanup = useMutation({
    mutationFn: () => api(`/projects/${project.id}`, { method: "DELETE" }),
    onSuccess: () => navigate("/projects"),
  });
  return (
    <div className="space-y-5">
      <Card>
        <h2 className="text-lg font-semibold">Project configuration</h2>
        <p className="mt-2 text-sm text-muted">
          Metadata and repository changes do not create a source version. A
          changed source strategy does, and every release keeps its original
          snapshot.
        </p>
        <form
          className="mt-5 grid gap-4 sm:grid-cols-2"
          onSubmit={(event) => {
            event.preventDefault();
            save.mutate();
          }}
        >
          <Input
            label="Project name"
            value={form.name}
            onChange={(event) => setForm({ ...form, name: event.target.value })}
            required
          />
          <Input
            label="Project slug"
            value={form.slug}
            onChange={(event) => setForm({ ...form, slug: event.target.value })}
            required
          />
          <Input
            label="GitHub owner"
            value={form.owner}
            onChange={(event) =>
              setForm({ ...form, owner: event.target.value })
            }
            required
          />
          <Input
            label="Repository"
            value={form.repository}
            onChange={(event) =>
              setForm({ ...form, repository: event.target.value })
            }
            required
          />
          <Input
            className="sm:col-span-2"
            label="HTTPS clone URL"
            type="url"
            value={form.clone_url}
            onChange={(event) =>
              setForm({ ...form, clone_url: event.target.value })
            }
            required
          />
          <Input
            label="Default branch"
            value={form.default_branch}
            onChange={(event) =>
              setForm({ ...form, default_branch: event.target.value })
            }
            required
          />
          <label className="flex min-h-11 items-center gap-3 self-end rounded-[var(--radius-sm)] border px-3 text-sm">
            <input
              type="checkbox"
              checked={form.private}
              onChange={(event) =>
                setForm({ ...form, private: event.target.checked })
              }
            />
            Private repository
          </label>
          {github && <SelectField label="GitHub connection" value={form.integration_id}
            onChange={(value) => setForm({ ...form, integration_id: value })}
            options={[{ value: "", label: "Public repository access" }, ...(integrations.data?.items || []).filter((item) => item.kind === "github").map((item) => ({ value: item.id, label: item.name }))]}
            hint="Select the credential for a private repository." />}
          <div className="sm:col-span-2">
            <Textarea
              label="Description"
              value={form.description}
              onChange={(event) =>
                setForm({ ...form, description: event.target.value })
              }
            />
          </div>
          {save.error && (
            <div className="sm:col-span-2">
              <ErrorState error={save.error} />
            </div>
          )}
          <div className="sm:col-span-2 flex items-center justify-between gap-4">
            <p className="text-xs text-muted">
              Source configuration version {project.source_strategy_version}
            </p>
            <Button type="submit" loading={save.isPending}>
              Save project
            </Button>
          </div>
        </form>
      </Card>
      {github && <RepositoryWebhook projectId={project.id} />}
      <Card>
        <h2 className="text-lg font-semibold">Immutable source strategy</h2>
        <pre className="mt-5 overflow-auto rounded-[var(--radius-md)] bg-canvas p-4 font-mono text-xs leading-6">
          {JSON.stringify(project.source_strategy, null, 2)}
        </pre>
      </Card>
      <Card>
        <h2 className="text-lg font-semibold text-danger">Cleanup project</h2>
        <p className="mt-2 text-sm leading-6 text-muted">
          Deletion is a reviewed cleanup job. It first removes owned runtime
          resources, then the database record.
        </p>
        <Button className="mt-5" variant="danger" onClick={() => setOpen(true)}>
          <Trash2 className="size-4" />
          Request project cleanup
        </Button>
      </Card>
      <Dialog
        open={open}
        onClose={() => setOpen(false)}
        title="Request project cleanup"
        description="This schedules destructive cleanup of resources DEEPLOi owns. External edits or drift will stop the job for review."
        destructive
        actions={
          <>
            <Button variant="secondary" onClick={() => setOpen(false)}>
              Cancel
            </Button>
            <Button
              variant="danger"
              loading={cleanup.isPending}
              onClick={() => cleanup.mutate()}
            >
              Request project cleanup
            </Button>
          </>
        }
      >
        <p className="text-sm text-muted">
          Persistent application volumes are not deleted automatically.
        </p>
        {cleanup.error && (
          <div className="mt-4">
            <ErrorState error={cleanup.error} />
          </div>
        )}
      </Dialog>
    </div>
  );
}

function RepositoryWebhook({ projectId }) {
  const client = useQueryClient();
  const { bootstrap } = useAuth();
  const [value, setValue] = useState("");
  const key = ["project-webhook", projectId];
  const secrets = useQuery({ queryKey: key, queryFn: () => api(`/secrets?scope_id=${encodeURIComponent(projectId)}`) });
  const configured = secrets.data?.items.some((item) => item.scope_type === "project" && item.name === "github_webhook_secret");
  const save = useMutation({
    mutationFn: () => api("/secrets", { method: "POST", body: { scope_type: "project", scope_id: projectId, name: "github_webhook_secret", value } }),
    onSuccess: () => {
      setValue("");
      void client.invalidateQueries({ queryKey: key });
      void client.invalidateQueries({ queryKey: ["secrets"] });
    },
  });
  const origin = bootstrap?.public_url || window.location.origin;
  const payloadUrl = new URL(`/api/webhooks/github/${projectId}`, origin).href;
  return <Card className="space-y-4">
    <div className="flex flex-wrap items-start justify-between gap-2">
      <h2 className="text-lg font-semibold">GitHub push webhook</h2>
      {!secrets.isPending && !secrets.error && <Status value={configured ? "configured" : "not_configured"} />}
    </div>
    <p className="text-sm text-muted">Add this payload URL in the repository’s GitHub webhook settings. Select <code>application/json</code> and push events, and enter the same secret in GitHub and DEEPLOi.</p>
    <Input label="Payload URL" readOnly value={payloadUrl} />
    <form className="grid items-end gap-3 sm:grid-cols-[minmax(0,1fr)_auto]" onSubmit={(event) => { event.preventDefault(); if (value.trim() && !save.isPending) save.mutate(); }}>
      <Input label="Webhook secret" type="password" value={value} autoComplete="new-password" onChange={(event) => setValue(event.target.value)} required />
      <Button type="submit" loading={save.isPending} disabled={!value.trim()}>Save webhook secret</Button>
    </form>
    {(secrets.error || save.error) && <ErrorState error={secrets.error || save.error} />}
    {save.isSuccess && <p role="status" className="text-sm text-success">Webhook secret saved.</p>}
    {!bootstrap?.public_demo && <GitHubPushHistory projectId={projectId} />}
  </Card>;
}

function firstDeploymentPath(projectId, page, environmentId) {
  return `/projects/${projectId}/${page}?${new URLSearchParams({ guide: "true", environment: environmentId })}`;
}

function firstDeploymentNext(project, environment) {
  if (environment.runtime_engine === "kubernetes") {
    return `/clusters?${new URLSearchParams({ plan: "true", environment: environment.id })}`;
  }
  return firstDeploymentPath(project.id, "releases", environment.id);
}

function FirstDeploymentStep({ title, children, actions }) {
  return <section className="mb-5 space-y-3 rounded-[var(--radius-md)] border border-accent/30 bg-accent-soft p-4">
    <h2 className="font-semibold">{title}</h2>
    <p className="text-sm leading-6 text-muted">{children}</p>
    {actions && <div className="flex flex-wrap items-center gap-3">{actions}</div>}
  </section>;
}

const guideLink = "inline-flex min-h-10 items-center rounded-[var(--radius-sm)] border bg-surface px-3 text-sm font-semibold hover:border-accent";

export function EnvironmentsPage() {
  const publicDemo = Boolean(useAuth().bootstrap?.public_demo);
  const { project } = useOutletContext();
  const client = useQueryClient();
  const [params, setParams] = useSearchParams();
  const editedId = publicDemo ? null : params.get("edit");
  const closeBranch = useCallback(() => setParams((current) => {
    const next = new URLSearchParams(current);
    next.delete("edit");
    return next;
  }, { replace: true }), [setParams]);
  const [open, setOpen] = useState(false);
  const [createGrantReady, setCreateGrantReady] = useState(false);
  const [placementEnvironment, setPlacementEnvironment] = useState(null);
  const [readinessEnvironment, setReadinessEnvironment] = useState(null);
  const [freezeEnvironment, setFreezeEnvironment] = useState(null);
  const [smokeEnvironment, setSmokeEnvironment] = useState(null);
  const [checkGateEnvironment, setCheckGateEnvironment] = useState(null);
  const [placement, setPlacement] = useState({ runtime_engine: "docker", docker_destination_id: "", cluster_id: "", kubernetes_namespace: "" });
  const [form, setForm] = useState({
    name: "Development",
    slug: "development",
    branch_pattern: "dev",
    docker_destination_id: "",
    runtime_engine: "docker",
    cluster_id: "",
    kubernetes_namespace: "",
  });
  const query = useQuery({
    queryKey: ["environments", project.id],
    queryFn: () => queries.environments(project.id),
    refetchInterval: (query) => query.state.data?.items.some((item) => item.freeze?.until) ? 30_000 : false,
  });
  const destinations = useQuery({
    queryKey: ["docker-destinations"],
    queryFn: queries.dockerDestinations,
  });
  const clusters = useQuery({
    queryKey: ["clusters"],
    queryFn: queries.clusters,
  });
  const mutation = useMutation({
    mutationFn: () =>
      api(`/projects/${project.id}/environments`, {
        method: "POST",
        body: {
          ...form,
          trigger_mode: "push",
          auto_deploy: form.runtime_engine === "docker" && form.slug !== "production",
          approval_required: form.runtime_engine === "kubernetes" || form.slug === "production",
          preview_policy: "candidate",
          health_path: "/health",
          readiness_timeout_seconds: 120,
          retention_count: 5,
          resource_limits: {},
        },
      }),
    onSuccess: () => {
      client.invalidateQueries({ queryKey: ["environments"] });
      client.invalidateQueries({ queryKey: ["project-groups"] });
      client.invalidateQueries({ queryKey: ["dashboard"] });
      setCreateGrantReady(false);
      setOpen(false);
    },
  });
  const placementMutation = useMutation({
    mutationFn: () => api(`/environments/${placementEnvironment.id}`, {
      method: "PUT",
      body: {
        name: placementEnvironment.name,
        slug: placementEnvironment.slug,
        branch_pattern: placementEnvironment.branch_pattern,
        trigger_mode: placementEnvironment.trigger_mode,
        auto_deploy: placementEnvironment.auto_deploy,
        approval_required: placementEnvironment.approval_required,
        preview_policy: placementEnvironment.preview_policy,
        health_path: placementEnvironment.health_path,
        readiness_timeout_seconds: placementEnvironment.readiness_timeout_seconds,
        retention_count: placementEnvironment.retention_count,
        resource_limits: placementEnvironment.resource_limits,
        ...placement,
      },
    }),
    onSuccess: () => {
      client.invalidateQueries({ queryKey: ["environments", project.id] });
      client.invalidateQueries({ queryKey: ["environments"] });
      setPlacementEnvironment(null);
    },
  });
  function openPlacement(item) {
    setPlacementEnvironment(item);
    setPlacement({
      runtime_engine: item.runtime_engine || "docker",
      docker_destination_id: item.docker_destination_id || "",
      cluster_id: item.cluster_id || "",
      kubernetes_namespace: item.kubernetes_namespace || `${project.slug}-${item.slug}`,
    });
    placementMutation.reset();
  }
  if (query.isLoading || destinations.isLoading || clusters.isLoading) return <LoadingState />;
  if (query.error || destinations.error || clusters.error)
    return <ErrorState error={query.error || destinations.error || clusters.error} />;
  const editing = query.data.items.find((item) => item.id === editedId);
  const guidedEnvironment = !publicDemo && params.get("guide") === "true"
    && query.data.items.find((item) => item.id === params.get("environment"));
  const connectedClusters = (clusters.data.items || []).filter((cluster) => cluster.status === "connected" && (!cluster.project_group_id || cluster.project_group_id === project.group_id));
  const formCluster = connectedClusters.find((cluster) => cluster.id === form.cluster_id);
  const createNeedsGrant = form.runtime_engine === "kubernetes" && formCluster?.ownership_class === "managed";
  function openNewEnvironment() {
    const template = query.data.items.find((item) => item.slug === "production") || query.data.items[0];
    if (template?.runtime_engine === "kubernetes") {
      setForm((current) => ({
        ...current,
        runtime_engine: "kubernetes",
        cluster_id: connectedClusters.some((cluster) => cluster.id === template.cluster_id) ? template.cluster_id : "",
        docker_destination_id: "",
        kubernetes_namespace: `${project.slug.slice(0, 62 - current.slug.length).replace(/-+$/, "")}-${current.slug}`,
      }));
    }
    setCreateGrantReady(false);
    mutation.reset();
    setOpen(true);
  }
  return (
    <div>
      {guidedEnvironment && <FirstDeploymentStep title={`Configure ${guidedEnvironment.name}`} actions={<>
        <Link className={guideLink} to={firstDeploymentPath(project.id, "secrets", guidedEnvironment.id)}>Set variables</Link>
        {guidedEnvironment.runtime_engine !== "kubernetes" && <>
          <Button variant="secondary" onClick={() => openPlacement(guidedEnvironment)}>Choose Docker host</Button>
          <Button variant="secondary" onClick={() => setReadinessEnvironment(guidedEnvironment)}>Edit readiness check</Button>
        </>}
        <Link className={guideLink} to={firstDeploymentNext(project, guidedEnvironment)}>{guidedEnvironment.runtime_engine === "kubernetes" ? "Plan application" : "Continue to release"}</Link>
      </>}>
        {guidedEnvironment.runtime_engine === "kubernetes"
          ? "Select an existing namespace your cluster credentials can deploy to. Review inherited variables and the repository manifest in the planner before applying."
          : "Add any variables the app needs and verify the readiness path. It must return a successful HTTP response when the app is ready."}
      </FirstDeploymentStep>}
      <div className="mb-5 flex items-center justify-between">
        <div>
          <h2 className="text-xl font-semibold">Environments</h2>
          <p className="mt-1 text-sm text-muted">
            Branches, variables, and runtime placement for this source.
          </p>
        </div>
        {!publicDemo && <Button onClick={openNewEnvironment}>
          <Plus className="size-4" />
          Add environment
        </Button>}
      </div>
      {!publicDemo && project.repository?.provider === "github" && <BranchPreviewEnvironments project={project} environments={query.data.items} />}
      <div className="grid gap-4 lg:grid-cols-2">
        {query.data.items.map((item) => (
          <Card key={item.id}>
            <div className="flex items-start justify-between">
              <div>
                <h3 className="font-semibold">{item.name}</h3>
                <p className="mt-2 font-mono text-xs text-muted">
                  {item.branch_pattern}
                </p>
              </div>
              {item.runtime_engine !== "kubernetes" && <Status value={item.auto_deploy ? "active" : "pending"} />}
            </div>
            <dl className="mt-5 grid grid-cols-2 gap-4 text-sm">
              <div>
                <dt className="text-xs text-muted">Trigger</dt>
                <dd className="mt-1 font-medium">
                  {item.runtime_engine === "kubernetes" && item.trigger_mode === "push" ? "Push prepares a review" : titleCase(item.trigger_mode)}
                </dd>
              </div>
              <div>
                <dt className="text-xs text-muted">{item.runtime_engine === "kubernetes" ? "Apply" : "Switch"}</dt>
                <dd className="mt-1 font-medium">
                  {item.runtime_engine === "kubernetes" ? "Manual review" : item.approval_required
                    ? "Manual approval"
                    : "Health-gated automatic"}
                </dd>
              </div>
              {item.runtime_engine !== "kubernetes" && <><div>
                <dt className="text-xs text-muted">Readiness</dt>
                <dd className="mt-1 font-medium">
                  <span className="break-all font-mono text-xs">{item.health_path || "/health"}</span>
                  <span className="block text-xs text-muted">{item.readiness_timeout_seconds ?? 120}s timeout</span>
                </dd>
              </div>
              <div>
                <dt className="text-xs text-muted">Retained</dt>
                <dd className="mt-1 font-medium">
                  {item.retention_count} releases
                </dd>
              </div></>}
              <div>
                <dt className="text-xs text-muted">Runtime</dt>
                <dd className="mt-1 flex items-center gap-2 font-medium">
                  {item.runtime_engine === "kubernetes" ? <CloudCog className="size-4 text-info" aria-hidden="true" /> : <Server className="size-4 text-accent" aria-hidden="true" />}
                  {item.runtime_engine === "kubernetes" ? "Kubernetes" : "Docker / Compose"}
                </dd>
              </div>
              <div>
                <dt className="text-xs text-muted">Destination</dt>
                <dd className="mt-1 font-medium">
                  {item.runtime_engine === "kubernetes" ? item.cluster_name : item.docker_destination_name || "This DEEPLOi host"}
                </dd>
              </div>
              {item.runtime_engine === "kubernetes" && <div className="col-span-2 rounded-[var(--radius-sm)] bg-surface-inset px-3 py-2"><dt className="text-xs text-muted">Dedicated namespace</dt><dd className="mt-1 font-mono text-xs font-semibold">{item.kubernetes_namespace}</dd></div>}
            </dl>
            {item.freeze && <p className="mt-3 rounded border border-warning/40 px-3 py-2 text-sm">
              <strong>Deployments frozen.</strong> {item.freeze.reason}
              {item.freeze.until && ` Until ${new Date(item.freeze.until * 1000).toLocaleString()}.`}
            </p>}
            {item.checkgate && <div className="mt-3"><CheckGateLink connection={item.checkgate} /></div>}
            <div className="mt-5 flex flex-wrap gap-2 border-t pt-4">
              {!publicDemo && <><Button variant="secondary" size="sm" onClick={() => setParams({ edit: item.id })}>Branch settings</Button>
              <Link to={`/projects/${project.id}/secrets?environment=${encodeURIComponent(item.id)}`} className="inline-flex min-h-[var(--control-sm)] items-center rounded-[var(--radius-sm)] border px-3 text-xs font-semibold hover:bg-surface-raised">Variables</Link>
              {item.runtime_engine !== "kubernetes" && <Button variant="secondary" size="sm" onClick={() => setReadinessEnvironment(item)}>Readiness settings</Button>}
              <Button variant="secondary" size="sm" onClick={() => openPlacement(item)}>Configure placement</Button>
              <Button variant="secondary" size="sm" onClick={() => setFreezeEnvironment(item)}>Deployment freeze</Button>
              <Button variant="secondary" size="sm" onClick={() => setSmokeEnvironment(item)}>Smoke check</Button>
              <Button variant="secondary" size="sm" onClick={() => setCheckGateEnvironment(item)}>CheckGate</Button></>}{item.runtime_engine === "kubernetes" && <Link to={`/clusters?plan=true&environment=${encodeURIComponent(item.id)}&application=${encodeURIComponent(project.slug)}&namespace=${encodeURIComponent(item.kubernetes_namespace)}`} className="inline-flex min-h-[var(--control-sm)] items-center gap-2 rounded-[var(--radius-sm)] border border-accent bg-accent px-3 text-xs font-semibold text-accent-ink hover:bg-accent-strong"><FileCode2 className="size-3.5" aria-hidden="true" />Plan application</Link>}</div>
          </Card>
        ))}
      </div>
      <Dialog
        open={open}
        onClose={() => setOpen(false)}
        title="Add environment"
        description="Choose the branch and runtime for this environment."
        actions={
          <>
            <Button variant="secondary" onClick={() => setOpen(false)}>
              Cancel
            </Button>
            <Button
              loading={mutation.isPending}
              disabled={form.runtime_engine === "kubernetes" && (!form.cluster_id || !form.kubernetes_namespace || (createNeedsGrant && !createGrantReady))}
              onClick={() => mutation.mutate()}
            >
              Add environment
            </Button>
          </>
        }
      >
        <div className="grid gap-4">
          <div className="flex flex-wrap gap-2">
            {[
              { name: "Production", slug: "production", branch_pattern: "main" },
              { name: "Development", slug: "development", branch_pattern: "dev" },
            ].map((preset) => <Button key={preset.slug} variant="secondary" size="sm" onClick={() => {
              setCreateGrantReady(false);
              setForm({ ...form, ...preset, kubernetes_namespace: form.runtime_engine === "kubernetes" ? `${project.slug}-${preset.slug}` : "" });
            }}>Use {preset.name} defaults</Button>)}
          </div>
          <Input
            label="Name"
            value={form.name}
            onChange={(e) => setForm({ ...form, name: e.target.value })}
          />
          <Input
            label="Slug"
            value={form.slug}
            onChange={(e) => setForm({ ...form, slug: e.target.value })}
          />
          <Input
            label="Branch"
            value={form.branch_pattern}
            onChange={(e) =>
              setForm({ ...form, branch_pattern: e.target.value })
            }
          />
          <SelectField label="Runtime" value={form.runtime_engine} onChange={(value) => { setCreateGrantReady(false); setForm({ ...form, runtime_engine: value, docker_destination_id: "", cluster_id: "", kubernetes_namespace: value === "kubernetes" ? `${project.slug}-${form.slug}` : "" }); }} options={[{ value: "docker", label: "Docker / Compose", detail: "Run on this host or a connected Docker server" }, { value: "kubernetes", label: "Kubernetes", detail: "Run in a dedicated namespace on one cluster" }]} />
          {form.runtime_engine === "docker" ? <SelectField
            label="Docker destination"
            hint="A release stays pinned to this engine through promotion, rollback, logs, and cleanup."
            value={form.docker_destination_id}
            onChange={(value) => setForm({ ...form, docker_destination_id: value })}
            options={[{ value: "", label: "This DEEPLOi host" }, ...destinations.data.items.filter((destination) => destination.status === "connected").map((destination) => ({ value: destination.id, label: destination.name }))]}
          /> : <><SelectField label="Kubernetes cluster" hint="Only successfully tested clusters can receive an environment." value={form.cluster_id} onChange={(value) => { setCreateGrantReady(false); setForm({ ...form, cluster_id: value }); }} options={connectedClusters.map((cluster) => ({ value: cluster.id, label: cluster.name, detail: `${cluster.ownership_class || 'external'} · ${cluster.distribution || 'generic'}` }))} /><Input label="Dedicated namespace" value={form.kubernetes_namespace} onChange={(event) => { setCreateGrantReady(false); setForm({ ...form, kubernetes_namespace: event.target.value }); }} hint="System namespaces are blocked. Keep one stable namespace per environment." />{createNeedsGrant && <NamespaceGrantReview key={`${form.cluster_id}:${form.kubernetes_namespace}`} clusterId={form.cluster_id} namespace={form.kubernetes_namespace} onReady={setCreateGrantReady} />}</>}
          {mutation.error && <ErrorState error={mutation.error} />}
        </div>
      </Dialog>
      {editing && <EnvironmentBranchDialog key={editing.id} environment={editing} onClose={closeBranch} />}
      <PlacementDialog environment={placementEnvironment} placement={placement} setPlacement={setPlacement} destinations={destinations.data.items} clusters={connectedClusters} mutation={placementMutation} onClose={() => setPlacementEnvironment(null)} />
      {freezeEnvironment && <DeploymentFreezeDialog environment={freezeEnvironment} onClose={() => setFreezeEnvironment(null)} />}
      {smokeEnvironment && <SmokeCheckSettings environment={smokeEnvironment} onClose={() => setSmokeEnvironment(null)} />}
      {checkGateEnvironment && <EnvironmentCheckGateDialog key={checkGateEnvironment.id}
        environment={checkGateEnvironment} onClose={() => setCheckGateEnvironment(null)} />}
      {readinessEnvironment && <DockerReadinessDialog environment={readinessEnvironment} onClose={() => setReadinessEnvironment(null)} />}
    </div>
  );
}

function DockerReadinessDialog({ environment, onClose }) {
  const [path, setPath] = useState(environment.health_path || "/health");
  const [timeout, setTimeout] = useState(String(environment.readiness_timeout_seconds ?? 120));
  const client = useQueryClient();
  const save = useMutation({
    mutationFn: () => api(`/environments/${encodeURIComponent(environment.id)}/readiness`, {
      method: "PUT", body: { health_path: path.trim(), readiness_timeout_seconds: Number(timeout) },
    }),
    onSuccess: async () => {
      await client.invalidateQueries({ queryKey: ["environments"] });
      void client.invalidateQueries({ queryKey: ["project-xray"] });
      onClose();
    },
  });
  return <Dialog open onClose={onClose} title={`${environment.name} readiness settings`}
    description="DEEPLOi uses this HTTP check when starting a Docker candidate." actions={<>
      <Button variant="secondary" onClick={onClose}>Cancel</Button>
      <Button type="submit" form="docker-readiness-form" loading={save.isPending}>Save readiness</Button>
    </>}>
    <form id="docker-readiness-form" className="grid gap-4" onSubmit={(event) => {
      event.preventDefault();
      if (!save.isPending) save.mutate();
    }}>
      <Input label="Health check path" value={path} onChange={(event) => setPath(event.target.value)} required maxLength={2048}
        hint="Enter a path on the application, such as /health/ready." />
      <Input label="Readiness timeout (seconds)" type="number" value={timeout} onChange={(event) => setTimeout(event.target.value)}
        min={1} max={900} step={1} required hint="How long to wait for the candidate to pass readiness." />
      {save.error && <ErrorState error={save.error} />}
    </form>
  </Dialog>;
}

function EnvironmentBranchDialog({ environment, onClose }) {
  const [branch, setBranch] = useState(environment.branch_pattern);
  const client = useQueryClient();
  const save = useMutation({
    mutationFn: () => api(`/environments/${environment.id}/branch`, { method: "PUT", body: { branch_pattern: branch.trim() } }),
    onSuccess: () => {
      void client.invalidateQueries({ queryKey: ["environments"] });
      void client.invalidateQueries({ queryKey: ["project-groups"] });
      onClose();
    },
  });
  return <Dialog open onClose={onClose} title={`${environment.name} branch`} actions={<>
    <Button variant="secondary" onClick={onClose}>Cancel</Button>
    <Button type="submit" form="environment-branch-form" loading={save.isPending} disabled={!branch.trim()}>Save branch</Button>
  </>}>
    <form id="environment-branch-form" className="grid gap-4" onSubmit={(event) => {
      event.preventDefault();
      if (branch.trim() && !save.isPending) save.mutate();
    }}>
      <Input label="Branch" value={branch} onChange={(event) => setBranch(event.target.value)} maxLength={256} required
        hint={environment.runtime_engine === "kubernetes" ? "The Kubernetes planner prepares deployment reviews from this branch." : undefined} />
      {save.error && <ErrorState error={save.error} />}
    </form>
  </Dialog>;
}

function PlacementDialog({ environment, placement, setPlacement, destinations, clusters, mutation, onClose }) {
  const [grantReady, setGrantReady] = useState(false);
  const selectedCluster = clusters.find((cluster) => cluster.id === placement.cluster_id);
  const managed = placement.runtime_engine === "kubernetes" && selectedCluster?.ownership_class === "managed";
  function updatePlacement(next) { setGrantReady(false); setPlacement(next); }
  return <Dialog open={Boolean(environment)} onClose={onClose} title="Configure runtime placement" description={environment ? `Choose where ${environment.name} runs. Existing workloads are not moved until you apply or release through the selected runtime.` : "Choose an environment runtime."} actions={<><Button variant="secondary" onClick={onClose}>Cancel</Button><Button loading={mutation.isPending} disabled={!environment || (placement.runtime_engine === "kubernetes" && (!placement.cluster_id || !placement.kubernetes_namespace || (managed && !grantReady)))} onClick={() => mutation.mutate()}>Save placement</Button></>}>
    <div className="grid gap-4">
      <SelectField label="Runtime" value={placement.runtime_engine} onChange={(value) => updatePlacement({ runtime_engine: value, docker_destination_id: "", cluster_id: "", kubernetes_namespace: value === "kubernetes" ? `${environment?.project_slug || ''}-${environment?.slug || ''}`.replace(/^-/, '') : "" })} options={[{ value: "docker", label: "Docker / Compose", detail: "Direct host or connected Docker server" }, { value: "kubernetes", label: "Kubernetes", detail: "Connected cluster and dedicated namespace" }]} />
      {placement.runtime_engine === "docker" ? <SelectField label="Docker destination" value={placement.docker_destination_id} onChange={(value) => updatePlacement({ ...placement, docker_destination_id: value, cluster_id: "", kubernetes_namespace: "" })} options={[{ value: "", label: "This DEEPLOi host" }, ...destinations.filter((destination) => destination.status === "connected").map((destination) => ({ value: destination.id, label: destination.name }))]} /> : <>
        <SelectField label="Kubernetes cluster" value={placement.cluster_id} onChange={(value) => updatePlacement({ ...placement, cluster_id: value, docker_destination_id: "" })} options={clusters.map((cluster) => ({ value: cluster.id, label: cluster.name, detail: `${cluster.ownership_class || 'external'} · ${cluster.distribution || 'generic'}` }))} />
        <Input label="Dedicated namespace" value={placement.kubernetes_namespace} onChange={(event) => updatePlacement({ ...placement, kubernetes_namespace: event.target.value })} hint="DEEPLOi rejects default and system namespaces." />
      </>}
      {managed && <NamespaceGrantReview key={`${placement.cluster_id}:${placement.kubernetes_namespace}`} clusterId={placement.cluster_id} namespace={placement.kubernetes_namespace} onReady={setGrantReady} />}
      {mutation.error && <ErrorState error={mutation.error} />}
      <div className="rounded-[var(--radius-sm)] border bg-surface-inset p-3 text-xs leading-5 text-muted">Changing placement records operator intent. It does not silently copy containers, delete the old runtime, or move persistent data.</div>
    </div>
  </Dialog>
}

function NamespaceGrantReview({ clusterId, namespace, onReady }) {
  const [confirmation, setConfirmation] = useState("");
  const grantPlan = useMutation({
    mutationFn: () => api(`/clusters/${clusterId}/namespace-grants/plan`, { method: "POST", body: { namespace } }),
    onSuccess: (data) => { setConfirmation(""); grant.reset(); onReady(Boolean(data.already_applied)); },
  });
  const grant = useMutation({
    mutationFn: () => api(`/clusters/${clusterId}/namespace-grants`, { method: "POST", body: { namespace, plan_id: grantPlan.data.plan_id, confirmation } }),
    onSuccess: () => onReady(true),
  });
  const expectedConfirmation = grantPlan.data ? `grant:${clusterId}:${namespace}:${grantPlan.data.plan_id}` : "";
  return <Card tone="inset" className="p-4">
    <div className="flex items-start gap-3"><ShieldCheck className="mt-0.5 size-5 shrink-0 text-accent" aria-hidden="true" /><div><h3 className="text-sm font-semibold">Scoped namespace access</h3><p className="mt-1 text-xs leading-5 text-muted">Managed credentials start read-only outside <span className="font-mono">deplj-system</span>. Review a namespaced Role and RoleBinding before this environment can be placed.</p></div></div>
    {!grantPlan.data && <Button className="mt-4 w-full" variant="secondary" loading={grantPlan.isPending} disabled={!namespace} onClick={() => grantPlan.mutate()}>Review namespace grant</Button>}
    {grantPlan.data && <div className="mt-4 grid gap-3">
      <div className="grid grid-cols-3 gap-2">{grantPlan.data.resources.map((resource) => <div key={resource} className="rounded-[var(--radius-sm)] border bg-surface px-2 py-2 text-center font-mono text-[0.6875rem] font-semibold">{resource}</div>)}</div>
      <p className="break-all font-mono text-[0.625rem] leading-5 text-muted">plan {grantPlan.data.plan_id}</p>
      {grantPlan.data.already_applied ? <div className="rounded-[var(--radius-sm)] bg-success-soft px-3 py-2 text-xs font-semibold text-success"><CheckCircle2 className="mr-2 inline size-3.5" aria-hidden="true" />This exact grant is already applied.</div> : grant.data ? <div className="rounded-[var(--radius-sm)] bg-success-soft px-3 py-2 text-xs font-semibold text-success"><CheckCircle2 className="mr-2 inline size-3.5" aria-hidden="true" />Namespace access verified and recorded.</div> : <><Input label="Type the exact grant confirmation" value={confirmation} onChange={(event) => setConfirmation(event.target.value)} hint={expectedConfirmation} /><Button loading={grant.isPending} disabled={confirmation !== expectedConfirmation} onClick={() => grant.mutate()}>Apply scoped access</Button></>}
    </div>}
    {(grantPlan.error || grant.error) && <div className="mt-4"><ErrorState error={grantPlan.error || grant.error} /></div>}
  </Card>
}

export function ReleasesPage() {
  const publicDemo = Boolean(useAuth().bootstrap?.public_demo);
  const { project } = useOutletContext();
  const navigate = useNavigate();
  const [params] = useSearchParams();
  const guided = !publicDemo && params.get("guide") === "true";
  const imageDigest = project.source_strategy?.kind === "image"
    ? project.source_strategy.image.split("@sha256:")[1] || ""
    : "";
  const sample = guided && params.get("sample") === "true" && project.source_strategy?.image === sampleImage
    && project.source_strategy?.runtime_port === samplePort;
  const client = useQueryClient();
  const envs = useQuery({
    queryKey: ["environments", project.id],
    queryFn: () => queries.environments(project.id),
  });
  const query = useQuery({
    queryKey: ["releases", project.id],
    queryFn: () => queries.releases(project.id),
    refetchInterval: 3000,
  });
  const [open, setOpen] = useState(false);
  const [form, setForm] = useState({ environment_id: "", commit_sha: "" });
  const mutation = useMutation({
    mutationFn: (revision = form) =>
      api(`/projects/${project.id}/releases`, {
        method: "POST",
        body: { ...revision, commit_sha: revision.commit_sha.trim(), ref_name: "manual", trigger_kind: "manual" },
      }),
    onSuccess: ({ id }) => {
      client.invalidateQueries({ queryKey: ["releases", project.id] });
      setOpen(false);
      void navigate(`/projects/${project.id}/releases/${encodeURIComponent(id)}${guided ? `?guide=true${sample ? "&sample=true" : ""}` : ""}`);
    },
  });
  const resolveBranch = useMutation({
    mutationFn: (id) => api(`/environments/${encodeURIComponent(id)}/branch-head`, { method: "POST" }),
    onSuccess: ({ commit_sha }, id) => {
      setForm((current) => current.environment_id === id ? { ...current, commit_sha } : current);
    },
  });
  if (query.isLoading || envs.isLoading) return <LoadingState />;
  if (query.error || envs.error) return <ErrorState error={query.error || envs.error} />;
  const dockerEnvironments = envs.data.items.filter((environment) => environment.runtime_engine !== "kubernetes");
  const kubernetesEnvironments = envs.data.items.filter((environment) => environment.runtime_engine === "kubernetes");
  const selectedEnvironment = dockerEnvironments.find((environment) => environment.id === form.environment_id);
  const guidedTarget = guided && dockerEnvironments.find((environment) => environment.id === params.get("environment"));
  const validRevision = /^(?:[a-f0-9]{40}|[a-f0-9]{64})$/i.test(form.commit_sha.trim());
  return (
    <div>
      {guidedTarget && <FirstDeploymentStep title="Review and queue the first release" actions={sample && <>
        <Button loading={mutation.isPending} onClick={() => mutation.mutate({ environment_id: guidedTarget.id, commit_sha: imageDigest })}>Queue sample deployment</Button>
        {mutation.error && !open && <ErrorState error={mutation.error} />}
      </>}>
        {sample ? `DEEPLOi will check the pinned Nginx image in ${guidedTarget.name}. You can promote it once it is ready.`
          : "Queue the pinned image or select the configured branch head. Once the candidate passes readiness checks, the release page shows whether it needs approval before promotion."}
      </FirstDeploymentStep>}
      <div className="mb-5 flex items-center justify-between">
        <div>
          <h2 className="text-xl font-semibold">Immutable releases</h2>
          <p className="mt-1 text-sm text-muted">
            {imageDigest
              ? "Every release pins the source image digest and configuration version."
              : "Every build pins a full commit and source configuration version."}
          </p>
        </div>
        {!publicDemo && !(sample && guidedTarget) && <Button
          disabled={!dockerEnvironments.length}
          onClick={() => {
            mutation.reset();
            resolveBranch.reset();
            const guidedId = guided && dockerEnvironments.find((environment) => environment.id === params.get("environment"))?.id;
            setForm({ environment_id: guidedId || dockerEnvironments[0]?.id || "", commit_sha: imageDigest });
            setOpen(true);
          }}
        >
          <Rocket className="size-4" />
          Queue release
        </Button>}
      </div>
      {kubernetesEnvironments.length > 0 && (
        <div className="mb-5 rounded-[var(--radius-md)] border border-accent/30 bg-accent-soft p-4">
          <div className="flex items-start gap-3">
            <CloudCog className="mt-0.5 size-5 shrink-0 text-accent" />
            <div className="min-w-0 flex-1">
              <p className="text-sm font-semibold">Kubernetes environments use application plans</p>
              <p className="mt-1 text-sm leading-6 text-muted">The immutable release pipeline on this page deploys Docker and Compose environments. Plan and apply each Kubernetes environment against its assigned cluster and namespace.</p>
              <div className="mt-3 flex flex-wrap gap-2">
                {kubernetesEnvironments.map((environment) => (
                  <Link key={environment.id} className="inline-flex min-h-9 items-center rounded-[var(--radius-sm)] border bg-surface px-3 text-sm font-medium hover:border-accent hover:text-accent" to={`/clusters?plan=true&environment=${encodeURIComponent(environment.id)}&application=${encodeURIComponent(project.slug)}&namespace=${encodeURIComponent(environment.kubernetes_namespace || "")}`}>
                    Plan {environment.name}
                  </Link>
                ))}
              </div>
            </div>
          </div>
        </div>
      )}
      {query.data.items.length ? (
        <div className="overflow-hidden rounded-[var(--radius-lg)] border">
          <div className="overflow-x-auto">
            <table className="w-full min-w-[44rem] text-left text-sm">
              <thead className="bg-surface-muted text-xs text-muted">
                <tr>
                  <th className="px-4 py-3 font-semibold">Commit</th>
                  <th className="px-4 py-3 font-semibold">Environment</th>
                  <th className="px-4 py-3 font-semibold">Trigger</th>
                  <th className="px-4 py-3 font-semibold">Created</th>
                  <th className="px-4 py-3 font-semibold">Status</th>
                </tr>
              </thead>
              <tbody className="divide-y bg-surface">
                {query.data.items.map((r) => (
                  <tr key={r.id} className="hover:bg-surface-raised">
                    <td>
                      <Link
                        className="block px-4 py-4 font-mono font-semibold hover:text-accent"
                        to={encodeURIComponent(r.id)}
                      >
                        {shortSha(r.commit_sha)}
                      </Link>
                    </td>
                    <td className="px-4 py-4">{r.environment_name}</td>
                    <td className="px-4 py-4 text-muted">
                      {titleCase(r.trigger_kind)}
                    </td>
                    <td className="px-4 py-4 text-muted">
                      {formatTime(r.created_at)}
                    </td>
                    <td className="px-4 py-4">
                      <Status value={r.status} />
                    </td>
                  </tr>
                ))}
              </tbody>
            </table>
          </div>
        </div>
      ) : (
        <EmptyState
          icon={GitCommit}
          title="No releases"
          description={imageDigest
            ? "Queue the pinned image digest to start the health-gated deployment."
            : "Queue a full commit SHA or configure GitHub webhooks to create releases on branch events."}
        />
      )}
      <Dialog
        open={open}
        onClose={() => setOpen(false)}
        title="Queue an immutable release"
        description="The release snapshots the current source strategy and secret-name set. Secret values are read only when used."
        actions={
          <>
            <Button variant="secondary" onClick={() => setOpen(false)}>
              Cancel
            </Button>
            <Button
              loading={mutation.isPending}
              disabled={!selectedEnvironment || !validRevision || resolveBranch.isPending}
              onClick={() => mutation.mutate()}
            >
              Queue release
            </Button>
          </>
        }
      >
        <div className="grid gap-4">
          <fieldset>
            <legend className="mb-2 text-sm font-medium">Environment</legend>
            <div className="grid gap-2">
              {dockerEnvironments.map((e) => (
                <label
                  key={e.id}
                  className={`flex min-h-11 cursor-pointer items-center gap-3 rounded-[var(--radius-sm)] border px-3 text-sm ${form.environment_id === e.id ? "border-accent bg-accent-soft" : "bg-surface"}`}
                >
                  <input type="radio" name="release-environment" checked={form.environment_id === e.id}
                    onChange={() => setForm({ ...form, environment_id: e.id })} disabled={mutation.isPending || resolveBranch.isPending} />
                  {e.name}
                </label>
              ))}
            </div>
          </fieldset>
          {open && selectedEnvironment && <ReleaseEnvironmentReview environment={selectedEnvironment} projectId={project.id} />}
          <Input
            label={imageDigest ? "Image sha256 digest" : "Full commit SHA"}
            className="font-mono"
            value={form.commit_sha}
            onChange={(e) => setForm({ ...form, commit_sha: e.target.value })}
            readOnly={Boolean(imageDigest) || resolveBranch.isPending}
            hint={imageDigest ? "This digest is pinned by the project's source configuration." : "Use the full 40- or 64-character hexadecimal commit SHA."}
          />
          {guided && !imageDigest && selectedEnvironment && <div>
            <Button variant="secondary" loading={resolveBranch.isPending} disabled={mutation.isPending} onClick={() => resolveBranch.mutate(selectedEnvironment.id)}>
              Use branch head ({selectedEnvironment.branch_pattern})
            </Button>
            {resolveBranch.error && <ErrorState error={resolveBranch.error} />}
          </div>}
          {mutation.error && <ErrorState error={mutation.error} />}
        </div>
      </Dialog>
    </div>
  );
}

function ReleaseEnvironmentReview({ environment, projectId }) {
  const originLabels = { environment: "Environment override", project_branch: "Source branch", group_branch: "Project branch", project_default: "Source default", group_default: "Project default" };
  const variables = useQuery({
    queryKey: ["effective-variables", environment.id],
    queryFn: () => queries.effectiveVariables(environment.id),
  });
  return <section className="space-y-3 rounded-[var(--radius-md)] border bg-surface-inset p-4" aria-label="Release configuration">
    <dl className="grid gap-3 text-sm sm:grid-cols-2">
      <div><dt className="text-xs text-muted">Docker destination</dt><dd className="mt-1 break-words font-medium">{environment.docker_destination_name || "This DEEPLOi host"}</dd></div>
      <div><dt className="text-xs text-muted">Readiness check</dt><dd className="mt-1 break-all font-mono text-xs">{environment.health_path || "/health"} ({environment.readiness_timeout_seconds ?? 120}s timeout)</dd></div>
      <div><dt className="text-xs text-muted">Promotion</dt><dd className="mt-1 font-medium">{environment.approval_required || !environment.auto_deploy ? "Manual approval" : "Automatic after readiness checks"}</dd></div>
      {environment.branch_pattern && <div><dt className="text-xs text-muted">Branch variables</dt><dd className="mt-1 break-all font-mono text-xs">{environment.branch_pattern}</dd></div>}
    </dl>
    <CheckGateLink connection={environment.checkgate} />
    <CheckGateReview environmentId={environment.id} connection={environment.checkgate} />
    <div className="border-t pt-3">
      <div className="flex flex-wrap items-center justify-between gap-2"><h3 className="text-sm font-semibold">Deployment variables</h3><Link to={`/projects/${projectId}/secrets?environment=${encodeURIComponent(environment.id)}`} className="text-xs font-semibold text-accent hover:underline">Manage variables</Link></div>
      {variables.isLoading ? <p className="mt-2 text-xs text-muted" role="status">Loading variable names</p> : variables.error ? <p className="mt-2 text-xs text-warning" role="status">Variable names are unavailable. The release will use the saved configuration.</p> : variables.data.items.length ? (
        <ul className="mt-2 flex flex-wrap gap-2">{variables.data.items.map((item) => <li key={item.runtime_name} className="break-all rounded border px-2 py-1 text-xs"><code>{item.runtime_name}</code> <span className="text-muted">{item.use_at_build ? "BuildKit secret" : "Runtime"}{originLabels[item.origin] && ` / ${originLabels[item.origin]}`}</span></li>)}</ul>
      ) : <p className="mt-2 text-xs text-muted">No variables configured for this environment.</p>}
    </div>
  </section>;
}

function SampleEndpoint({ releaseId }) {
  const deployments = useQuery({ queryKey: ["deployments"], queryFn: queries.deployments });
  const deployment = deployments.data?.items.find((item) => item.release_id === releaseId && item.active);
  const detail = useQuery({
    queryKey: ["deployment", deployment?.id],
    queryFn: () => queries.deployment(deployment.id),
    enabled: Boolean(deployment),
  });
  const service = detail.data?.services.find((item) => item.name === "app" && item.host_port > 0);
  if (!service) return null;
  const url = `http://${service.host_address}:${service.host_port}/`;
  return <section className="space-y-2 rounded-[var(--radius-md)] border bg-surface p-4">
    <h2 className="font-semibold">Your sample app is running</h2>
    <p className="text-sm text-muted">Open the Nginx welcome page from a device that can reach your Docker host.</p>
    <a className="inline-flex min-h-10 items-center font-semibold text-accent underline" href={url} target="_blank" rel="noopener noreferrer">Open sample app</a>
    <p className="break-all font-mono text-xs text-muted">{url}</p>
  </section>;
}

export function ReleaseDetailPage() {
  const { bootstrap, user } = useAuth();
  const publicDemo = Boolean(bootstrap?.public_demo);
  const [promotionOpen, setPromotionOpen] = useState(false);
  const { project } = useOutletContext();
  const [params] = useSearchParams();
  const { releaseId } = useParams();
  const client = useQueryClient();
  const [selectedStage, setSelectedStage] = useState("all");
  const query = useQuery({
    queryKey: ["release", releaseId],
    queryFn: () => queries.release(releaseId),
    refetchInterval: 2000,
  });
  const promote = useMutation({
    mutationFn: () => api(`/releases/${releaseId}/promote`, { method: "POST" }),
    onSuccess: () =>
      client.invalidateQueries({ queryKey: ["release", releaseId] }),
  });
  const rollback = useMutation({
    mutationFn: () =>
      api(`/releases/${releaseId}/rollback`, { method: "POST" }),
    onSuccess: () =>
      client.invalidateQueries({ queryKey: ["release", releaseId] }),
  });
  if (query.isLoading) return <LoadingState />;
  if (query.error) return <ErrorState error={query.error} />;
  const {
    release,
    events,
    job_events: jobEvents,
    pipeline = { stages: [], active_stage: null, status: release.status },
  } = query.data;
  const awaitingApprovals = release.approval_rejected || release.approval_expired || release.approval_count < release.required_reviewers;
  const activeStage =
    pipeline.stages.find((stage) => stage.id === pipeline.active_stage) ||
    pipeline.stages.find((stage) => stage.state === "running") ||
    pipeline.stages.find((stage) => stage.state === "failed");
  const failedStage = pipeline.stages.find((stage) => stage.state === "failed");
  const terminalEntries = releaseTerminalEntries(
    release,
    pipeline.stages,
    jobEvents,
    selectedStage,
  );
  const elapsed = releaseElapsed(release);
  return (
    <div className="space-y-5">
      <Link
        to=".."
        relative="path"
        className="inline-flex min-h-10 items-center gap-2 text-sm text-muted hover:text-foreground"
      >
        <ArrowLeft className="size-4" />
        Releases
      </Link>
      {!publicDemo && params.get("guide") === "true" && <FirstDeploymentStep title="Follow the deployment" actions={<Link className={guideLink} to={`/projects/${project.id}/logs`}>Open deployments and logs</Link>}>
        Follow the pipeline below. If approval is required, review the candidate and promote it when ready. Open deployments and logs to find the running app and its address.
      </FirstDeploymentStep>}
      {!publicDemo && params.get("sample") === "true" && project.source_strategy?.image === sampleImage
        && release.status === "active" && <SampleEndpoint releaseId={release.id} />}
      <div className="flex flex-wrap items-start justify-between gap-4">
        <div>
          <p className="mb-2 text-xs font-semibold uppercase tracking-[0.16em] text-accent">
            Build run
          </p>
          <p className="font-mono text-3xl font-semibold">
            {shortSha(release.commit_sha)}
          </p>
          <p className="mt-2 text-sm text-muted">
            {release.environment_name} · started by {release.actor}
          </p>
          <CheckGateLink connection={release.checkgate} />
        </div>
        <div className="flex flex-wrap items-center gap-2">
          {!publicDemo && user?.role === "owner" && release.image_source && !release.branch_preview && release.status === "active" &&
            <Button variant="secondary" onClick={() => setPromotionOpen(true)}>Promote to environment</Button>}
          {promotionOpen && <EnvironmentPromotion projectId={project.id} release={release}
            onClose={() => setPromotionOpen(false)} />}
          <Status value={pipeline.status || release.status} />
          {!publicDemo && !release.branch_preview && release.status === "ready" && (
            <Button
              disabled={awaitingApprovals}
              loading={promote.isPending}
              onClick={() => promote.mutate()}
            >
              <Rocket className="size-4" />
              Promote
            </Button>
          )}
          {!publicDemo && !release.branch_preview && ["retired", "rolled_back"].includes(release.status) && (
            <Button
              variant="secondary"
              loading={rollback.isPending}
              onClick={() => rollback.mutate()}
            >
              <RotateCcw className="size-4" />
              Roll back route
            </Button>
          )}
        </div>
      </div>
      {release.status === "ready" && <ReleaseComparison id={release.id} expanded approval={
        release.approval_rejected ? "Deployment rejected." : release.approval_expired ? "Deployment approval expired."
          : release.required_reviewers > 0 ? `${release.approval_count} of ${release.required_reviewers} deployment approvals recorded`
            : "Ready for manual promotion"
      } />}
      <CheckGateReview environmentId={release.environment_id} connection={release.checkgate} />
      {release.status === "ready" && release.group_id && (release.required_reviewers > 0 || release.approval_rejected) && (
        <Card className="flex flex-wrap items-center justify-between gap-3">
          {release.group_id && <Link className="text-sm font-semibold text-accent-strong underline" to={`/projects/groups/${release.group_id}#project-releases`}>Open project approvals</Link>}
        </Card>
      )}
      {(promote.error || rollback.error) && (
        <ErrorState error={promote.error || rollback.error} />
      )}
      <SmokeCheckResult check={release.smoke_check} />
      <Card className="overflow-hidden p-0">
        <div className="grid gap-px bg-border sm:grid-cols-3">
          <RunMetric label="Current stage" value={activeStage?.label || titleCase(release.status)} detail={activeStage ? titleCase(activeStage.state) : "Run state"} />
          <RunMetric label="Elapsed" value={elapsed} detail={release.finished_at ? "Total duration" : "Still running"} />
          <RunMetric label="Attempt" value={`${activeStage?.attempt || pipeline.stages[0]?.attempt || 0} / ${activeStage?.max_attempts || pipeline.stages[0]?.max_attempts || 0}`} detail={`${jobEvents.length} durable events`} />
        </div>
        <div className="border-t p-5">
          <div className="flex flex-wrap items-end justify-between gap-3">
            <div>
              <h2 className="font-semibold">Step timeline</h2>
              <p className="mt-1 text-xs text-muted">
                Select a stage to isolate its logs. State comes from the durable release ledger.
              </p>
            </div>
            {selectedStage !== "all" && (
              <Button variant="ghost" size="sm" onClick={() => setSelectedStage("all")}>
                Show full run
              </Button>
            )}
          </div>
          <ol className="scroll-cue mt-4 flex gap-2 overflow-x-auto pb-2" aria-label="Build and deployment stages">
            {pipeline.stages.map((stage) => (
              <li key={stage.id} className="min-w-[9.5rem] flex-1">
                <button
                  type="button"
                  aria-pressed={selectedStage === stage.id}
                  aria-label={`${stage.label}, ${stage.state}, ${formatDuration(stage.duration_ms)}`}
                  onClick={() => setSelectedStage(stage.id)}
                  className={`group flex min-h-[5.5rem] w-full flex-col justify-between rounded-[var(--radius-sm)] border p-3 text-left transition-colors ${selectedStage === stage.id ? "border-accent bg-accent-soft" : stage.state === "failed" ? "border-danger bg-danger-soft" : stage.state === "running" ? "border-info bg-info-soft" : "bg-surface-muted hover:border-border-strong"}`}
                >
                  <span className="flex items-center justify-between gap-2">
                    <PipelineStageIcon state={stage.state} />
                    <span className="font-mono text-[0.625rem] uppercase tracking-[0.1em] text-muted">
                      {titleCase(stage.state)}
                    </span>
                  </span>
                  <span>
                    <span className="block text-sm font-semibold">{stage.label}</span>
                    <span className="mt-1 block font-mono text-[0.6875rem] text-muted">
                      {formatDuration(stage.duration_ms)}
                    </span>
                  </span>
                </button>
              </li>
            ))}
          </ol>
        </div>
      </Card>

      <div className="grid gap-5 xl:grid-cols-[minmax(0,1.55fr)_minmax(19rem,0.7fr)]">
        <div className="min-w-0">
          <LiveTerminal
            key={selectedStage}
            initialEntries={terminalEntries}
            title={`release.${shortSha(release.commit_sha)}${selectedStage === "all" ? ".all" : `.${selectedStage}`}`}
            polling
            releaseOutput={{ releaseId, stage: selectedStage }}
          />
        </div>
        <div className="grid content-start gap-5">
          {failedStage ? (
            <Card className="border-danger bg-danger-soft">
              <div className="flex gap-3">
                <XCircle className="mt-0.5 size-5 shrink-0 text-danger" aria-hidden="true" />
                <div className="min-w-0">
                  <p className="text-xs font-semibold uppercase tracking-[0.14em] text-danger">{failedStage.label} failed</p>
                  <h2 className="mt-2 break-words font-semibold">{failedStage.failure?.category ? titleCase(failedStage.failure.category) : "Build process stopped"}</h2>
                  <p className="mt-2 break-words text-sm leading-6 text-muted">{failedStage.failure?.message || release.error_message || "The worker stopped before this stage completed."}</p>
                  <dl className="mt-4 grid grid-cols-2 gap-3 border-t border-danger/20 pt-4 text-xs">
                    <div><dt className="text-muted">Attempt</dt><dd className="mt-1 font-mono font-semibold">{failedStage.attempt} of {failedStage.max_attempts}</dd></div>
                    <div><dt className="text-muted">Last safe action</dt><dd className="mt-1 font-semibold">{failedStage.id === "promote" ? "Keep current route" : "Fix and release again"}</dd></div>
                  </dl>
                  <p className="mt-4 rounded-[var(--radius-sm)] bg-surface/70 p-3 text-xs leading-5 text-muted">{failedStage.next_action}</p>
                </div>
              </div>
            </Card>
          ) : activeStage?.next_retry_at ? (
            <Card className="border-warning bg-warning-soft">
              <div className="flex gap-3">
                <Clock3 className="mt-0.5 size-5 shrink-0 text-warning" aria-hidden="true" />
                <div>
                  <p className="text-xs font-semibold uppercase tracking-[0.14em] text-warning">Retry scheduled</p>
                  <h2 className="mt-2 font-semibold">{activeStage.label} will retry automatically</h2>
                  <p className="mt-2 text-sm leading-6 text-muted">Attempt {activeStage.attempt} of {activeStage.max_attempts} stopped safely. The next worker lease is eligible {formatTime(activeStage.next_retry_at)}.</p>
                </div>
              </div>
            </Card>
          ) : (
            <Card>
              <div className="flex gap-3">
                <TerminalSquare className="mt-0.5 size-5 shrink-0 text-accent" aria-hidden="true" />
                <div>
                  <h2 className="font-semibold">Inspectable by default</h2>
                  <p className="mt-2 text-sm leading-6 text-muted">Logs refresh every two seconds, remain attached to their stage, and are redacted before the API returns them.</p>
                </div>
              </div>
            </Card>
          )}
          <Card>
            <h2 className="font-semibold">Release identity</h2>
            <dl className="mt-4 grid gap-4 text-sm">
              <div>
                <dt className="text-xs text-muted">Full commit</dt>
                <dd className="mt-1 break-all font-mono">
                  {release.commit_sha}
                </dd>
              </div>
              <div>
                <dt className="text-xs text-muted">Reference</dt>
                <dd className="mt-1 wrap-anywhere font-mono">{release.ref_name}</dd>
              </div>
              <div>
                <dt className="text-xs text-muted">Created</dt>
                <dd className="mt-1">{formatTime(release.created_at)}</dd>
              </div>
            </dl>
          </Card>
          <Card>
            <h2 className="font-semibold">State history</h2>
            <ol className="mt-4 max-h-64 space-y-4 overflow-auto">
              {[...events].reverse().map((event) => (
                <li key={event.id} className="border-l border-border pl-3">
                  <div className="flex flex-wrap items-center justify-between gap-2">
                    <p className="text-xs font-semibold">{titleCase(event.to_status)}</p>
                    <time className="font-mono text-[0.625rem] text-muted">{formatTime(event.created_at)}</time>
                  </div>
                  <p className="mt-1 text-xs leading-5 text-muted">{event.message}</p>
                </li>
              ))}
            </ol>
          </Card>
          <Card className="bg-warning-soft">
            <div className="flex gap-3 text-warning">
              <AlertTriangle className="mt-0.5 size-5 shrink-0" />
              <div>
                <h2 className="font-semibold">Rollback boundary</h2>
                <p className="mt-2 text-sm leading-6">
                  Traffic and runtime state can roll back. Database migrations
                  and shared persistent data cannot.
                </p>
              </div>
            </div>
          </Card>
        </div>
      </div>
    </div>
  );
}

function RunMetric({ label, value, detail }) {
  return (
    <div className="bg-surface p-4">
      <p className="text-[0.6875rem] font-semibold uppercase tracking-[0.12em] text-muted">{label}</p>
      <p className="mt-2 truncate font-mono text-lg font-semibold">{value}</p>
      <p className="mt-1 text-xs text-muted">{detail}</p>
    </div>
  );
}

function PipelineStageIcon({ state }) {
  const className = "size-4";
  if (state === "succeeded") return <CheckCircle2 className={`${className} text-success`} aria-hidden="true" />;
  if (state === "failed") return <XCircle className={`${className} text-danger`} aria-hidden="true" />;
  if (state === "canceled" || state === "skipped") return <Ban className={`${className} text-muted`} aria-hidden="true" />;
  if (state === "running") return <Clock3 className={`${className} text-info`} aria-hidden="true" />;
  return <CircleDashed className={`${className} text-muted`} aria-hidden="true" />;
}


function formatDuration(durationMs) {
  if (durationMs == null) return "Not started";
  if (durationMs < 1000) return `${durationMs} ms`;
  const seconds = Math.floor(durationMs / 1000);
  if (seconds < 60) return `${seconds}s`;
  const minutes = Math.floor(seconds / 60);
  return `${minutes}m ${seconds % 60}s`;
}

function releaseElapsed(release) {
  if (!release.started_at) return "Not started";
  const end = release.finished_at ? new Date(release.finished_at).getTime() : Date.now();
  return formatDuration(Math.max(0, end - new Date(release.started_at).getTime()));
}

export function ProjectSecretsPage() {
  const { project } = useOutletContext();
  const [showScopes, setShowScopes] = useState(false);
  const [params, setParams] = useSearchParams();
  const environments = useQuery({
    queryKey: ["environments", project.id],
    queryFn: () => queries.environments(project.id),
  });
  if (environments.isLoading) return <LoadingState label="Loading environments" />;
  if (environments.error) return <ErrorState error={environments.error} retry={environments.refetch} />;
  const items = environments.data.items;
  const selected = items.find((item) => item.id === params.get("environment")) || items[0];
  const guided = params.get("guide") === "true";
  return <section className="space-y-4">
    {guided && selected && <FirstDeploymentStep title={`Set variables for ${selected.name}`} actions={<>
      <Link className={guideLink} to={firstDeploymentPath(project.id, "environments", selected.id)}>Back to environment</Link>
      <Link className={guideLink} to={firstDeploymentNext(project, selected)}>Continue to deployment</Link>
    </>}>
      Save the variables your app needs for this environment. If the app runs with its defaults, continue to deployment.
    </FirstDeploymentStep>}
    <div className="flex flex-wrap items-end justify-between gap-3">
      <h2 className="text-xl font-semibold">Environment variables</h2>
      {selected && <div className="w-full sm:max-w-72"><SelectField label="Environment" value={selected.id}
        options={items.map((item) => ({ value: item.id, label: item.name }))}
        onChange={(id) => setParams({ environment: id, ...(guided ? { guide: "true" } : {}) }, { replace: true })} /></div>}
    </div>
    <Button variant="secondary" size="sm" aria-expanded={showScopes} onClick={() => setShowScopes(!showScopes)}>Source and branch variables</Button>
    {showScopes && <ScopedVariables scope="project" ownerId={project.id} title="Source and branch variables" initialRuntime={selected?.runtime_engine === "kubernetes" ? "kubernetes" : "docker"} />}
    {!selected ? <EmptyState icon={KeyRound} title="Add an environment first"
      action={<Link to={`/projects/${project.id}/environments`} className="inline-flex min-h-9 items-center text-sm font-semibold text-accent">Open environments</Link>} />
      : selected.runtime_engine === "kubernetes" ? <Card>
        <h3 className="font-semibold">{selected.name}</h3>
        <p className="mt-2 text-sm text-muted">Review inherited variables in the application planner. Set per-component overrides in the manifest or planner.</p>
        <Link to={`/clusters?plan=true&environment=${encodeURIComponent(selected.id)}&application=${encodeURIComponent(project.slug)}&namespace=${encodeURIComponent(selected.kubernetes_namespace)}`}
          className="mt-3 inline-flex min-h-9 items-center text-sm font-semibold text-accent">Open application planner</Link>
      </Card> : <EnvironmentVariables key={selected.id} environment={selected} project={project} />}
  </section>;
}

const emptyVariable = { name: "", value: "", use_at_build: false };

function EnvironmentVariables({ environment, project }) {
  const client = useQueryClient();
  const [variable, setVariable] = useState(emptyVariable);
  const [saved, setSaved] = useState("");
  const [importOpen, setImportOpen] = useState(false);
  const links = useQuery({
    queryKey: ["environment-secrets", environment.id],
    queryFn: () => queries.environmentSecrets(environment.id),
  });
  async function refresh() {
    await client.invalidateQueries({ queryKey: ["environment-secrets", environment.id] });
    void client.invalidateQueries({ queryKey: ["effective-variables", environment.id] });
    void client.invalidateQueries({ queryKey: ["project-xray", project.id] });
  }
  const save = useMutation({
    mutationFn: ({ name, value, use_at_build }) => api(`/environments/${environment.id}/variables/${encodeURIComponent(name)}`, {
      method: "PUT", body: { value, use_at_build },
    }),
    onSuccess: async (_result, { name }) => {
      await refresh();
      setVariable(emptyVariable);
      setSaved(`${name} saved for ${environment.name}.`);
    },
  });
  const remove = useMutation({
    mutationFn: (name) => api(`/environments/${environment.id}/secrets/${encodeURIComponent(name)}`, { method: "DELETE" }),
    onSuccess: async (_result, name) => {
      await refresh();
      setSaved(`${name} removed from ${environment.name}.`);
    },
  });
  const nameValid = /^[A-Za-z_][A-Za-z0-9_]{0,127}$/.test(variable.name);
  return <>
    <div className="grid items-start gap-4 lg:grid-cols-[minmax(0,1fr)_minmax(18rem,0.8fr)]">
      <Card className="p-0">
        <h3 className="border-b px-4 py-3 font-semibold">{environment.name} variables</h3>
        {links.isLoading ? <LoadingState label="Loading variables" /> : links.error ? <div className="p-4"><ErrorState error={links.error} retry={links.refetch} /></div> : links.data.items.length ? (
          <ul className="divide-y">{links.data.items.map((item) => <li key={item.runtime_name} className="flex flex-wrap items-center justify-between gap-3 p-4">
            <div className="min-w-0">
              <p className="break-all font-mono text-sm font-semibold">{item.runtime_name}</p>
              <p className="mt-1 text-xs text-muted">{item.use_at_build ? "BuildKit secret" : "Runtime"}{item.direct ? "" : " · Linked vault value"}</p>
            </div>
            <div className="flex gap-2">
              <Button variant="secondary" size="sm" disabled={save.isPending} onClick={() => {
                save.reset();
                setSaved("");
                setVariable({ name: item.runtime_name, value: "", use_at_build: item.use_at_build });
              }}>Replace value<span className="sr-only"> for {item.runtime_name}</span></Button>
              <Button variant="ghost" size="sm" disabled={remove.isPending} onClick={() => remove.mutate(item.runtime_name)}>Remove<span className="sr-only"> {item.runtime_name}</span></Button>
            </div>
          </li>)}</ul>
        ) : <p className="p-4 text-sm text-muted">No variables set for this environment.</p>}
        {remove.error && <div className="p-4"><ErrorState error={remove.error} /></div>}
      </Card>
      <Card>
        <div className="flex flex-wrap items-center justify-between gap-2">
          <h3 className="font-semibold">Add or replace a variable</h3>
          <Button variant="secondary" size="sm" disabled={!links.data || links.isError} onClick={() => setImportOpen(true)}>Import .env</Button>
        </div>
        <form className="mt-4 grid gap-4" onSubmit={(event) => {
          event.preventDefault();
          if (nameValid && !save.isPending) { setSaved(""); save.mutate(variable); }
        }}>
          <Input label="Variable name" value={variable.name} onChange={(event) => setVariable({ ...variable, name: event.target.value })}
            maxLength={128} placeholder="API_URL" required autoComplete="off" />
          {variable.use_at_build
            ? <Textarea label="Value" value={variable.value} onChange={(event) => setVariable({ ...variable, value: event.target.value })} autoComplete="off" />
            : <Input label="Value" type="password" value={variable.value} onChange={(event) => setVariable({ ...variable, value: event.target.value })} autoComplete="new-password" />}
          <label className="flex min-h-10 items-center gap-3 text-sm">
            <input type="checkbox" className="size-6 accent-[var(--color-accent)]" checked={variable.use_at_build} onChange={(event) => setVariable({ ...variable, use_at_build: event.target.checked })} />
            Use as a BuildKit secret
          </label>
          {save.error && <ErrorState error={save.error} />}
          <Button type="submit" loading={save.isPending} disabled={!nameValid}>Save variable</Button>
          <p className="text-xs leading-5 text-muted">Values are encrypted and used by new releases for {environment.name}.</p>
          {saved && <p role="status" className="text-xs font-semibold text-success">{saved}</p>}
        </form>
      </Card>
    </div>
    {importOpen && <DockerVariableImportDialog destination={environment.name} path={`/environments/${encodeURIComponent(environment.id)}/variables`} existing={links.data.items}
      onClose={() => setImportOpen(false)} onSaved={async (count) => {
        await refresh();
        setImportOpen(false);
        setSaved(`${count} variable${count === 1 ? "" : "s"} imported for ${environment.name}.`);
      }} />}
    <VaultBindings projectId={project.id} environmentId={environment.id} onChange={refresh} />
  </>;
}

function VaultBindings({ projectId, environmentId, onChange }) {
  const client = useQueryClient();
  const [expanded, setExpanded] = useState(false);
  const secrets = useQuery({ queryKey: ["secrets"], queryFn: queries.secrets, enabled: expanded });
  const items = (secrets.data?.items || []).filter((item) => item.scope_type === "project" && item.scope_id === projectId);
  const [secret, setSecret] = useState({ name: "", value: "" });
  const [binding, setBinding] = useState({ secret_id: "", runtime_name: "", use_at_build: false });
  const store = useMutation({
    mutationFn: () => api("/secrets", { method: "POST", body: { scope_type: "project", scope_id: projectId, ...secret } }),
    onSuccess: () => {
      setSecret({ name: "", value: "" });
      void client.invalidateQueries({ queryKey: ["secrets"] });
    },
  });
  const link = useMutation({
    mutationFn: () => api(`/environments/${environmentId}/secrets`, { method: "POST", body: binding }),
    onSuccess: async () => {
      setBinding({ secret_id: "", runtime_name: "", use_at_build: false });
      await onChange();
    },
  });

  return <details className="rounded-[var(--radius-lg)] border bg-surface" onToggle={(event) => setExpanded(event.currentTarget.open)}>
    <summary className="min-h-11 cursor-pointer px-4 py-3 text-sm font-semibold">Shared vault values</summary>
    {expanded && <div className="grid gap-5 border-t p-4 lg:grid-cols-2">
      <form className="space-y-3" onSubmit={(event) => { event.preventDefault(); if (secret.name.trim() && secret.value && !store.isPending) store.mutate(); }}>
        <h3 className="text-sm font-semibold">Store a source-level value</h3>
        <Input label="Vault name" value={secret.name} onChange={(event) => setSecret({ ...secret, name: event.target.value })} required />
        <Input label="Vault value" type="password" value={secret.value} onChange={(event) => setSecret({ ...secret, value: event.target.value })} required autoComplete="new-password" />
        {store.error && <ErrorState error={store.error} />}
        <Button variant="secondary" type="submit" loading={store.isPending}>Store value</Button>
      </form>
      <form className="space-y-3" onSubmit={(event) => { event.preventDefault(); if (binding.secret_id && binding.runtime_name && !link.isPending) link.mutate(); }}>
        <h3 className="text-sm font-semibold">Use a vault value in this environment</h3>
        {secrets.error && <ErrorState error={secrets.error} />}
        <SelectField label="Vault value" value={binding.secret_id} options={items.map((item) => ({ value: item.id, label: item.name }))}
          disabled={!items.length} onChange={(id) => setBinding({ ...binding, secret_id: id, runtime_name: items.find((item) => item.id === id)?.name || "" })} />
        <Input label="Runtime variable name" value={binding.runtime_name} onChange={(event) => setBinding({ ...binding, runtime_name: event.target.value })} required />
        <label className="flex min-h-10 items-center gap-3 text-sm">
          <input type="checkbox" className="size-6 accent-[var(--color-accent)]" checked={binding.use_at_build}
            onChange={(event) => setBinding({ ...binding, use_at_build: event.target.checked })} />
          Use as a BuildKit secret
        </label>
        {link.error && <ErrorState error={link.error} />}
        <Button variant="secondary" type="submit" loading={link.isPending} disabled={!binding.secret_id || !binding.runtime_name}>Link value</Button>
      </form>
    </div>}
  </details>;
}
