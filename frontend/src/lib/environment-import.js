export function parseEnvironmentImport(text) {
  const values = new Map()
  for (const [index, raw] of text.split(/\r?\n/).entries()) {
    const line = raw.trim()
    if (!line || line.startsWith('#')) continue
    const assignment = /^(?:export\s+)?([A-Za-z_][A-Za-z0-9_]{0,127})\s*=(.*)$/.exec(raw.trimStart())
    if (!assignment) throw new Error(`Line ${index + 1} needs a variable name followed by =.`)
    const [, name, rawValue] = assignment
    if (values.has(name)) throw new Error(`Line ${index + 1} repeats ${name}.`)
    values.set(name, parseValue(rawValue, index + 1))
    if (values.size > 64) throw new Error('Import up to 64 variables at a time.')
  }
  return [...values].map(([name, value]) => ({ name, value }))
}

function parseValue(raw, lineNumber) {
  const value = raw.trim()
  const quote = value[0]
  if (quote === '"' || quote === "'") {
    const match = quote === '"'
      ? /^"((?:[^"\\]|\\.)*)"\s*(?:#.*)?$/.exec(value)
      : /^'([^']*)'\s*(?:#.*)?$/.exec(value)
    if (!match) throw new Error(`Line ${lineNumber} needs a closing quote on the same line.`)
    return quote === '"' ? match[1].replace(/\\(["\\])/g, '$1') : match[1]
  }
  return raw.replace(/\s+#.*$/, '').trim()
}
