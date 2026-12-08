import { useEffect, useRef, useState } from 'react'
import { Link, useLocation, useNavigate } from 'react-router'
import { useMutation } from '@tanstack/react-query'
import { ArrowLeft, ArrowRight, Check, ShieldCheck } from 'lucide-react'
import { api } from '../lib/api'
import { useAuth } from '../app/providers'
import { Button, ErrorState, Input } from '../components/ui'

function AuthShell({ eyebrow, title, description, children }) {
  return <main className="grid min-h-screen bg-canvas lg:grid-cols-[minmax(0,1.05fr)_minmax(28rem,0.95fr)]"><section className="hidden border-r bg-surface p-12 lg:flex lg:flex-col lg:justify-between"><div className="flex items-center gap-2 font-semibold"><img src="/deeploi-logo.png" alt="" width="36" height="36" className="size-9 shrink-0" />DEEPLOi</div><div className="max-w-2xl"><p className="text-sm font-semibold text-accent">{eyebrow}</p><h1 className="mt-4 max-w-[14ch] text-5xl font-semibold leading-[1.05] tracking-[-0.04em]">{title}</h1><p className="mt-5 max-w-xl text-lg leading-8 text-muted">{description}</p></div><p className="text-xs leading-5 text-muted">Administrative control plane. Docker socket access is root-equivalent host access. Keep this service authenticated and behind TLS.</p></section><section className="grid place-items-center p-5 sm:p-10"><div className="w-full max-w-md"><div className="mb-8 flex items-center gap-2 font-semibold lg:hidden"><img src="/deeploi-logo.png" alt="" width="36" height="36" className="size-9 shrink-0" />DEEPLOi</div>{children}</div></section></main>
}

export function AuthPage() {
  const auth = useAuth()
  const location = useLocation()
  const [form, setForm] = useState({ username: location.state?.username || '', password: '' })
  const mutation = useMutation({ mutationFn: () => api('/auth/login', { method: 'POST', body: form }), onSuccess: auth.completeAuth })
  return <AuthShell eyebrow="Operator access" title="Deploy with evidence, not assumptions." description="Sign in to inspect builds, verify candidates, switch traffic, and recover failed work from one durable timeline."><div><p className="text-sm font-semibold text-accent">Welcome back</p><h2 className="mt-2 text-3xl font-semibold tracking-tight">Sign in</h2><p className="mt-2 text-sm leading-6 text-muted">Sign in with your DEEPLOi account.</p>{mutation.error && <div className="mt-5"><ErrorState error={mutation.error} /></div>}<form className="mt-7 grid gap-5" onSubmit={(event) => { event.preventDefault(); mutation.mutate() }}><Input label="Username" autoComplete="username" value={form.username} onChange={(event) => setForm({ ...form, username: event.target.value })} required /><Input label="Password" type="password" autoComplete="current-password" value={form.password} onChange={(event) => setForm({ ...form, password: event.target.value })} required /><Button type="submit" size="lg" loading={mutation.isPending}>Sign in</Button></form></div></AuthShell>
}

export function InvitationPage() {
  const auth = useAuth()
  const location = useLocation()
  const navigate = useNavigate()
  const token = new URLSearchParams(location.hash.slice(1)).get('token')
  const [password, setPassword] = useState('')
  const [confirmation, setConfirmation] = useState('')
  const mutation = useMutation({
    mutationFn: () => api('/auth/accept-invitation', { method: 'POST', body: { token, password } }),
    onSuccess: ({ username }) => navigate('/login', { replace: true, state: { username } }),
  })
  const signOut = useMutation({ mutationFn: auth.signOut })
  const error = mutation.error || signOut.error
  return <AuthShell eyebrow="Project access" title="Join a project" description="Accept an invitation from the DEEPLOi installation owner.">
    <h2 className="text-3xl font-semibold">Accept invitation</h2>
    <div className="mt-4 grid gap-4">
      {error && <ErrorState error={error} />}
      {!token ? <p className="text-sm text-muted">Open the invitation link provided by the owner.</p> : auth.user ?
        <><p className="text-sm text-muted">Sign out of {auth.user.username} to create your invited account.</p><Button variant="secondary" loading={signOut.isPending} onClick={() => signOut.mutate()}>Sign out</Button></> :
        <form className="grid gap-4" onSubmit={(event) => {
          event.preventDefault()
          if (password === confirmation) mutation.mutate()
        }}>
          <Input label="Choose a password" type="password" autoComplete="new-password" value={password} minLength={12} maxLength={256} onChange={(event) => setPassword(event.target.value)} required />
          <Input label="Confirm password" type="password" autoComplete="new-password" value={confirmation} error={confirmation && password !== confirmation ? 'Passwords must match' : undefined} onChange={(event) => setConfirmation(event.target.value)} required />
          <Button type="submit" loading={mutation.isPending} disabled={password !== confirmation}>Create account</Button>
        </form>}
      <Link to="/login" className="w-fit text-sm font-medium text-accent-strong underline">Back to sign in</Link>
    </div>
  </AuthShell>
}

const setupSteps = ['Owner account', 'Connection']

export function SetupPage() {
  const auth = useAuth()
  const fullSetup = Boolean(auth.bootstrap?.full_setup)
  const [step, setStep] = useState(0)
  const [confirmPassword, setConfirmPassword] = useState('')
  const [passwordError, setPasswordError] = useState(false)
  const heading = useRef(null)
  const [form, setForm] = useState({
    setup_token: '',
    username: '',
    password: '',
    public_url: auth.bootstrap?.public_url || window.location.origin,
    host_address: auth.bootstrap?.defaults?.host_address || '',
  })
  const mutation = useMutation({
    mutationFn: () => api('/setup', { method: 'POST', body: form }),
    onSuccess: (session) => {
      auth.completeAuth({
        ...session,
        bootstrap: {
          ...auth.bootstrap,
          configured: true,
          public_url: form.public_url.trim(),
          defaults: { ...auth.bootstrap?.defaults, host_address: form.host_address.trim() },
        },
      })
    },
  })

  useEffect(() => { heading.current?.focus() }, [step])

  function update(field, value) {
    setForm((current) => ({ ...current, [field]: value }))
    if (field === 'password') setPasswordError(false)
  }

  function submit(event) {
    event.preventDefault()
    if (step === 0) {
      if (form.password !== confirmPassword) {
        setPasswordError(true)
        event.currentTarget.elements.namedItem('confirmPassword').focus()
        return
      }
      setStep(1)
      return
    }
    mutation.mutate()
  }

  return <AuthShell eyebrow={fullSetup ? 'DEEPLOi Full preview' : 'DEEPLOi Connect'}
    title="Set up your deployment console."
    description={fullSetup ? 'Create your owner account, then review and install a local Kubernetes cluster.' : 'Create the owner account and confirm how DEEPLOi reaches your deployment host.'}>
    <ol className="mb-7 grid grid-cols-2 gap-3" aria-label="Setup progress">
      {setupSteps.map((label, index) => <li key={label} aria-current={index === step ? 'step' : undefined}
        className={`flex min-w-0 items-center gap-2 rounded-[var(--radius-sm)] border px-3 py-2 text-xs font-semibold ${index === step ? 'border-accent bg-accent-soft text-accent-strong' : 'text-muted'}`}>
        <span className="grid size-5 shrink-0 place-items-center rounded-full bg-surface-inset font-mono" aria-hidden="true">
          {index < step ? <Check className="size-3.5" /> : index + 1}
        </span>
        {label}
      </li>)}
    </ol>

    <h2 ref={heading} tabIndex={-1} className="text-3xl font-semibold tracking-tight">
      {step === 0 ? 'Create your owner account' : 'Confirm your connection'}
    </h2>
    <p className="mt-2 text-sm leading-6 text-muted">
      {step === 0 ? 'Use the first-run token from your installation to claim this console.' : 'Confirm the console URL and the address of the machine that runs DEEPLOi.'}
    </p>

    {mutation.error && <div className="mt-5"><ErrorState error={mutation.error} /></div>}
    <form className="mt-6 grid gap-4" onSubmit={submit}>
      {step === 0 ? <>
        <Input label="First-run setup token" type="password" autoComplete="one-time-code" value={form.setup_token}
          onChange={(event) => update('setup_token', event.target.value)} required minLength={24} maxLength={256} />
        <Input label="Owner username" autoComplete="username" value={form.username}
          onChange={(event) => update('username', event.target.value)} required minLength={3} maxLength={64} />
        <Input label="Owner password" type="password" autoComplete="new-password" hint="Use at least 12 characters."
          value={form.password} onChange={(event) => update('password', event.target.value)} required minLength={12} maxLength={256} />
        <Input label="Confirm password" name="confirmPassword" type="password" autoComplete="new-password"
          value={confirmPassword} onChange={(event) => { setConfirmPassword(event.target.value); setPasswordError(false) }}
          error={passwordError ? 'Enter the same password again.' : undefined} required />
        <Button type="submit" size="lg">Continue<ArrowRight className="size-4" aria-hidden="true" /></Button>
      </> : <>
        <Input label="Public URL" type="url" hint="Use the HTTPS origin for your console, or a loopback HTTP URL for local access."
          value={form.public_url} onChange={(event) => update('public_url', event.target.value)} required />
        <Input label="Deployment host address" hint={fullSetup ? 'Use the host’s LAN IPv4 address for the local Kubernetes node.' : 'Use the LAN or VPN IPv4 address reachable by your ingress proxy.'}
          value={form.host_address} onChange={(event) => update('host_address', event.target.value)} required />
        {fullSetup && <p className="flex items-start gap-2 rounded-[var(--radius-sm)] border bg-surface p-3 text-xs leading-5 text-muted">
          <ShieldCheck className="mt-0.5 size-4 shrink-0 text-accent" aria-hidden="true" />
          Next you’ll review the k3s install plan before DEEPLOi starts the host service.
        </p>}
        <div className="grid gap-3 sm:grid-cols-[auto_1fr]">
          <Button type="button" variant="secondary" size="lg" disabled={mutation.isPending} onClick={() => setStep(0)}><ArrowLeft className="size-4" aria-hidden="true" />Back</Button>
          <Button type="submit" size="lg" loading={mutation.isPending}>Create owner and continue</Button>
        </div>
      </>}
    </form>
  </AuthShell>
}
