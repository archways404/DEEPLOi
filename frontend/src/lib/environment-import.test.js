import { describe, expect, it } from 'vitest'
import { parseEnvironmentImport } from './environment-import'

describe('parseEnvironmentImport', () => {
  it('handles comments, CRLF, quoted values, empty values, and literal references', () => {
    expect(parseEnvironmentImport([
      '# environment', 'export API_URL=https://example.test/a#fragment',
      'QUOTED="hello \\"world\\"" # note', "LITERAL='\u0024API_URL # value'",
      'EMPTY= # unset', 'TRIM=value # comment',
    ].join('\r\n'))).toEqual([
      { name: 'API_URL', value: 'https://example.test/a#fragment' },
      { name: 'QUOTED', value: 'hello "world"' },
      { name: 'LITERAL', value: '$API_URL # value' },
      { name: 'EMPTY', value: '' },
      { name: 'TRIM', value: 'value' },
    ])
  })

  it('reports the line of an invalid, incomplete, or repeated assignment', () => {
    expect(() => parseEnvironmentImport('GOOD=1\nNOT-VALID=2')).toThrow('Line 2')
    expect(() => parseEnvironmentImport('GOOD=1\nGOOD=2')).toThrow('Line 2 repeats GOOD')
    expect(() => parseEnvironmentImport('GOOD="secret-value')).toThrow('Line 1 needs a closing quote')
  })
})
