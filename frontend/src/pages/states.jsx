import { ArrowLeft, FileQuestion } from 'lucide-react'
import { Link } from 'react-router'
import { EmptyState } from '../components/ui'

export function NotFoundPage() {
  return <main className="grid min-h-screen place-items-center bg-canvas p-6"><div className="w-full max-w-lg"><EmptyState icon={FileQuestion} title="This page does not exist" description="The address may be stale, or the resource was removed during cleanup." action={<Link to="/dashboard" className="inline-flex items-center gap-2 text-sm font-semibold text-accent"><ArrowLeft className="size-4" />Return to dashboard</Link>} /></div></main>
}
