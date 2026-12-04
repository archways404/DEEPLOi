import { shortSha } from "./utils";

export function releaseTerminalEntries(release, stages, jobEvents, selectedStage) {
  const visibleStages = selectedStage === "all" ? stages : stages.filter((stage) => stage.id === selectedStage);
  return visibleStages.map((stage) => {
    const events = jobEvents.filter((event) => event.stage === stage.id);
    return {
      source: stage.id,
      project_name: shortSha(release.commit_sha),
      environment_name: release.environment_name,
      available: true,
      logs: events.map((event) => {
        const program = event.metadata?.program ? `${event.metadata.program}${event.metadata.stream ? `:${event.metadata.stream}` : ""}` : event.event_type;
        const exitCode = Number.isInteger(event.metadata?.exit_code) ? ` exit code=${event.metadata.exit_code}` : "";
        return `${event.created_at} ${event.level.toUpperCase()} [${stage.id}] ${program}${exitCode} ${event.message}`;
      }).join("\n"),
    };
  });
}
