import { act, cleanup, fireEvent, render, screen, within } from '@testing-library/react'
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
  cleanup()
  vi.unstubAllGlobals()
  MockEventSource.latest = null
})

describe('live terminal', () => {
  it('highlights literal search matches across ANSI formatting', () => {
    render(<LiveTerminal initialEntries={[{ source: 'web', available: true, logs: 'INFO UP\u001b[31mSTREAM\u001b[0m [api] ready\nINFO upstream XapiY ready' }]} />)

    const filter = screen.getByRole('textbox', { name: 'Filter terminal output' })
    fireEvent.change(filter, { target: { value: 'upstream [api]' } })

    expect(screen.getByText('UPSTREAM [api]').tagName).toBe('MARK')
    expect(screen.queryByText(/XapiY/)).not.toBeInTheDocument()
    expect(screen.getByText('INFO')).toHaveClass('text-info')

    fireEvent.change(filter, { target: { value: '' } })
    expect(screen.getByText(/XapiY/)).toBeInTheDocument()
  })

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

  it('freezes polled build output while paused and highlights build semantics', () => {
    const first = [{ source: 'build', available: true, logs: '2026-11-24T10:00:00.000Z INFO [build] npm exited with status 0' }]
    const second = [{ source: 'build', available: true, logs: '2026-11-24T10:00:02.000Z ERROR [build] npm exited with status 1' }]
    const { rerender } = render(<LiveTerminal title="release.test.build" polling initialEntries={first} />)
    const terminal = within(screen.getByRole('region', { name: 'release.test.build live terminal' }))

    expect(terminal.getByRole('status')).toHaveTextContent('polling')
    expect(terminal.getByText('[build]')).toHaveClass('text-accent')
    expect(terminal.getByText('npm')).toHaveClass('text-info')
    expect(terminal.getByText('exited with status 0')).toHaveClass('text-success')

    fireEvent.click(terminal.getByRole('button', { name: 'Pause' }))
    rerender(<LiveTerminal title="release.test.build" polling initialEntries={second} />)
    expect(terminal.getByText('exited with status 0')).toBeInTheDocument()
    expect(terminal.queryByText('exited with status 1')).not.toBeInTheDocument()

    fireEvent.click(terminal.getByRole('button', { name: 'Resume' }))
    expect(terminal.getByText('exited with status 1')).toHaveClass('text-danger')
  })

  it('reports a dropped stream and reconnects after an operator pause', () => {
    vi.stubGlobal('EventSource', MockEventSource)
    render(<LiveTerminal title="reconnect.runtime" streamUrl="/api/logs/events" initialEntries={[]} />)
    const terminal = within(screen.getByRole('region', { name: 'reconnect.runtime live terminal' }))
    const firstStream = MockEventSource.latest

    act(() => firstStream.onerror())
    expect(terminal.getByRole('status')).toHaveTextContent('reconnecting')

    fireEvent.click(terminal.getByRole('button', { name: 'Pause' }))
    expect(firstStream.close).toHaveBeenCalledOnce()
    expect(terminal.getByRole('status')).toHaveTextContent('paused')

    fireEvent.click(terminal.getByRole('button', { name: 'Resume' }))
    const replacementStream = MockEventSource.latest
    expect(replacementStream).not.toBe(firstStream)
    act(() => replacementStream.onopen())
    expect(terminal.getByRole('status')).toHaveTextContent('live')
  })
})
