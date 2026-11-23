import { act, render, screen } from '@testing-library/react'
import { afterEach, describe, expect, it, vi } from 'vitest'
import { LiveTerminal } from './live-terminal'

class MockEventSource {
  static latest = null
  constructor(url) {
    this.url = url
    MockEventSource.latest = this
  }
  close = vi.fn()
}

afterEach(() => {
  vi.unstubAllGlobals()
  MockEventSource.latest = null
})

describe('live terminal', () => {
  it('renders highlighted initial output and replaces it with streamed snapshots', () => {
    vi.stubGlobal('EventSource', MockEventSource)
    render(<LiveTerminal title="test.runtime" streamUrl="/api/logs/events" initialEntries={[{ source: 'api', available: true, logs: '2026-11-24T10:00:00.000Z INFO GET /ready status=200' }]} />)

    expect(screen.getByText('INFO')).toHaveClass('text-info')
    expect(screen.getByText('status=200')).toHaveClass('text-success')
    expect(screen.getByRole('button', { name: 'Pause' })).toBeInTheDocument()

    act(() => {
      MockEventSource.latest.onmessage({ data: JSON.stringify({ items: [{ source: 'api', available: true, logs: '2026-11-24T10:00:02.000Z ERROR POST /jobs status=500' }] }) })
    })

    expect(screen.getByText('ERROR')).toHaveClass('text-danger')
    expect(screen.getByText('status=500')).toHaveClass('text-danger')
  })
})
