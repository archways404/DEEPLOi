import { test as base } from '@playwright/test'

export { expect } from '@playwright/test'

export const test = base.extend({
  page: async ({ page }, run) => {
    await page.route('**/api/changelog', (route) => route.fulfill({ json: [] }))
    await run(page)
  },
})
