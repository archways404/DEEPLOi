import { render, screen } from '@testing-library/react'
import { describe, expect, it } from 'vitest'
import { Button, Status } from './ui'

describe('shared primitives', () => {
  it('announces loading buttons as busy and disabled', () => {
    render(<Button loading>Deploy</Button>)
    const button = screen.getByRole('button', { name: /deploy/i })
    expect(button).toBeDisabled()
    expect(button).toHaveAttribute('aria-busy', 'true')
  })

  it('renders status with text rather than color alone', () => {
    render(<Status value="manual_action_required" />)
    expect(screen.getByText('Manual Action Required')).toBeInTheDocument()
  })
})
