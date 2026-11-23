import { expect, test } from '@playwright/test'

const routes = ['/clusters', '/deployments']

for (const route of routes) {
  test(`${route} meets rendered contrast and target-size gates`, async ({ page }) => {
    await page.goto(route)

    const contrastFailures = await page.locator('body').evaluate((body) => {
      const channel = (value) => {
        const normalized = value / 255
        return normalized <= 0.03928 ? normalized / 12.92 : ((normalized + 0.055) / 1.055) ** 2.4
      }
      const luminance = ([red, green, blue]) => 0.2126 * channel(red) + 0.7152 * channel(green) + 0.0722 * channel(blue)
      const ratio = (first, second) => {
        const [high, low] = [luminance(first), luminance(second)].sort((a, b) => b - a)
        return (high + 0.05) / (low + 0.05)
      }
      const canvas = document.createElement('canvas')
      canvas.width = 1
      canvas.height = 1
      const context = canvas.getContext('2d', { willReadFrequently: true })
      const rgba = (value) => {
        if (!value || !context) return null
        context.clearRect(0, 0, 1, 1)
        context.fillStyle = value
        context.fillRect(0, 0, 1, 1)
        const [red, green, blue, alpha] = context.getImageData(0, 0, 1, 1).data
        return [red, green, blue, alpha / 255]
      }
      const background = (element) => {
        const stack = []
        let current = element
        while (current) {
          const color = rgba(getComputedStyle(current).backgroundColor)
          if (color && color[3] > 0) {
            stack.push(color)
            if (color[3] >= 1) break
          }
          current = current.parentElement
        }
        let result = [255, 255, 255]
        for (let index = stack.length - 1; index >= 0; index -= 1) {
          const [red, green, blue, alpha] = stack[index]
          result = [red * alpha + result[0] * (1 - alpha), green * alpha + result[1] * (1 - alpha), blue * alpha + result[2] * (1 - alpha)]
        }
        return result
      }

      return [...body.querySelectorAll('*')].flatMap((element) => {
        if (['SCRIPT', 'STYLE', 'SVG', 'PATH', 'USE'].includes(element.tagName)) return []
        if (element.matches(':disabled, [aria-disabled="true"]')) return []
        if (![...element.childNodes].some((node) => node.nodeType === Node.TEXT_NODE && node.textContent.trim())) return []
        const style = getComputedStyle(element)
        if (!element.getClientRects().length || style.visibility === 'hidden' || Number(style.opacity) === 0) return []
        const foreground = rgba(style.color)
        if (!foreground) return []
        const fontSize = Number.parseFloat(style.fontSize)
        const bold = Number.parseInt(style.fontWeight, 10) >= 700
        const required = fontSize >= 24 || (fontSize >= 18.66 && bold) ? 3 : 4.5
        const measured = ratio(foreground, background(element))
        return measured + 0.01 < required ? [{ text: element.textContent.trim().slice(0, 40), measured, required }] : []
      })
    })

    const smallTargets = await page.locator('a[href]:visible, button:visible, input:visible, textarea:visible, select:visible').evaluateAll((elements) => elements.flatMap((element) => {
      const rect = element.getBoundingClientRect()
      return rect.width < 24 || rect.height < 24 ? [{ label: element.textContent.trim() || element.getAttribute('aria-label') || element.tagName, width: rect.width, height: rect.height }] : []
    }))

    expect(contrastFailures).toEqual([])
    expect(smallTargets).toEqual([])
  })

  test(`${route} reflows without page-level horizontal scrolling`, async ({ page }) => {
    for (const width of [320, 414]) {
      await page.setViewportSize({ width, height: 800 })
      await page.goto(route)
      const overflow = await page.locator('html').evaluate((element) => element.scrollWidth - element.clientWidth)
      expect(overflow, `${route} overflowed at ${width}px`).toBeLessThanOrEqual(1)
    }
  })
}

test('deployment terminal is keyboard operable and restores focus', async ({ page }) => {
  await page.goto('/deployments')
  const trigger = page.getByRole('button', { name: 'Logs' }).first()
  await trigger.focus()
  await trigger.press('Enter')

  const dialog = page.getByRole('dialog', { name: 'Launchpad runtime' })
  await expect(dialog).toBeVisible()
  await expect(page.getByRole('log')).toBeVisible()
  await expect(dialog.getByText(/^live$/i)).toBeVisible()

  await page.keyboard.press('Escape')
  await expect(dialog).toBeHidden()
  await expect(trigger).toBeFocused()
})

test('skip link reaches the main content', async ({ page }) => {
  await page.goto('/clusters')
  const skipLink = page.getByRole('link', { name: 'Skip to main content' })
  await skipLink.focus()
  await expect(skipLink).toBeFocused()
  await skipLink.press('Enter')
  await expect(page.locator('#main-content')).toBeFocused()
})
