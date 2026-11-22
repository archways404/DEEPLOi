import { describe, expect, it } from 'vitest'
import { shortSha, titleCase } from './utils'

describe('formatting helpers', () => {
  it('shortens immutable commit identities', () => {
    expect(shortSha('1234567890abcdef')).toBe('12345678')
  })

  it('turns state machine values into labels', () => {
    expect(titleCase('manual_action_required')).toBe('Manual Action Required')
  })
})
