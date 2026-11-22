import { clsx } from 'clsx'
import { twMerge } from 'tailwind-merge'

export function cn(...values) {
  return twMerge(clsx(values))
}

export function formatTime(value) {
  if (!value) return 'Not yet'
  return new Intl.DateTimeFormat(undefined, { dateStyle: 'medium', timeStyle: 'short' }).format(new Date(value))
}

export function shortSha(value = '') {
  return value.slice(0, 8)
}

export function titleCase(value = '') {
  return value.replaceAll('_', ' ').replace(/\b\w/g, (letter) => letter.toUpperCase())
}
