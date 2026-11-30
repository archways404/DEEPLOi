export function scalingLabel(component) {
  const scaling = component.scaling
  if (!scaling) {
    if (component.replicas == null) return 'Scaling not recorded'
    return component.replicas === 1 ? 'Single instance' : `Fixed · ${component.replicas}`
  }
  if (scaling.mode === 'automatic') return `Automatic · ${scaling.min_replicas} to ${scaling.max_replicas}`
  if (scaling.mode === 'fixed') return `Fixed · ${scaling.desired_replicas}`
  return 'Single instance'
}
