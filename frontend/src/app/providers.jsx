import { createContext, useContext, useEffect, useMemo, useState } from 'react'
import { useQueryClient } from '@tanstack/react-query'
import { api, setCsrfToken } from '../lib/api'

const AuthContext = createContext(null)

export function AuthProvider({ children }) {
  const queryClient = useQueryClient()
  const [state, setState] = useState({ loading: true, configured: null, user: null, error: null })

  useEffect(() => {
    let active = true
    async function load() {
      try {
        const bootstrap = await api('/bootstrap')
        if (!active) return
        if (bootstrap.demo_mode) {
          const session = await api('/demo/session', { method: 'POST' })
          setCsrfToken(session.csrf_token)
          if (active) setState({ loading: false, configured: true, user: session.user, error: null, bootstrap })
          return
        }
        if (!bootstrap.configured) {
          setState({ loading: false, configured: false, user: null, error: null, bootstrap })
          return
        }
        try {
          const session = await api('/auth/me')
          setCsrfToken(session.csrf_token)
          if (active) setState({ loading: false, configured: true, user: session.user, error: null, bootstrap })
        } catch (error) {
          if (active) setState({ loading: false, configured: true, user: null, error: error.status === 401 ? null : error, bootstrap })
        }
      } catch (error) {
        if (active) setState({ loading: false, configured: null, user: null, error })
      }
    }
    load()
    return () => { active = false }
  }, [])

  const value = useMemo(() => ({
    ...state,
    completeAuth(result) {
      queryClient.clear()
      setCsrfToken(result.csrf_token)
      setState((current) => ({
        ...current,
        configured: true,
        user: result.user,
        error: null,
        bootstrap: result.bootstrap ?? current.bootstrap,
        setupDestination: result.bootstrap?.full_setup ? '/clusters?install=true' : null,
      }))
    },
    async signOut() {
      if (state.bootstrap?.demo_mode) return
      await api('/auth/logout', { method: 'POST' })
      setCsrfToken(null)
      queryClient.clear()
      setState((current) => ({ ...current, user: null }))
    },
  }), [state, queryClient])

  return <AuthContext.Provider value={value}>{children}</AuthContext.Provider>
}

// This hook intentionally shares the provider module so auth state has one owner.
// eslint-disable-next-line react-refresh/only-export-components
export function useAuth() {
  const value = useContext(AuthContext)
  if (!value) throw new Error('useAuth must be used inside AuthProvider')
  return value
}
