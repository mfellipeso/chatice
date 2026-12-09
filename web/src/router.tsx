import { createRootRoute, createRoute, createRouter, Outlet, redirect } from '@tanstack/react-router'
import { queryClient, sessionQuery } from './api'
import { Admin, AdminLogin } from './pages/admin'
import { Balance } from './pages/balance'
import { Card, Cards } from './pages/cards'
import { Consent } from './pages/consent'
import { Fixed } from './pages/fixed'
import { Home } from './pages/home'
import { Login } from './pages/login'
import { Pots } from './pages/pots'
import { Profile } from './pages/profile'
import { Shopping, ShoppingList } from './pages/shopping'
import { Transactions } from './pages/transactions'
import { Wishes } from './pages/wishes'
import { Shell } from './shell'
import { filters } from './ui'

const root = createRootRoute({
  component: Shell,
  errorComponent: ({ error }) => (
    <p className="error" role="alert">
      ✗ {(error as Error).message}
    </p>
  ),
  notFoundComponent: () => <p className="dim empty">└ 404</p>,
})

// The where-to-return of a sign-in: the raw path and query (OAuth parameters stay exact).
const here = () => location.pathname + location.search

/** Household pages: a signed-in user. */
const user = createRoute({
  getParentRoute: () => root,
  id: 'user',
  beforeLoad: async () => {
    const s = await queryClient.ensureQueryData(sessionQuery)
    if (!s?.user) throw redirect({ to: '/login', search: { next: here() } })
  },
  component: Outlet,
})

/** The admin area: the admin's session. */
const admin = createRoute({
  getParentRoute: () => root,
  id: 'admin',
  beforeLoad: async () => {
    const s = await queryClient.ensureQueryData(sessionQuery)
    if (!s?.admin) throw redirect({ to: '/admin/login' })
  },
  component: Outlet,
})

const page = (path: string, component: () => React.ReactNode) =>
  createRoute({ getParentRoute: () => user, path, component, validateSearch: filters })

const routeTree = root.addChildren([
  user.addChildren([
    page('/', Home),
    page('/transactions', Transactions),
    page('/shopping', Shopping),
    page('/shopping/$id', ShoppingList),
    page('/cards', Cards),
    page('/cards/$id', Card),
    page('/balance', Balance),
    page('/pots', Pots),
    page('/fixed', Fixed),
    page('/wishes', Wishes),
    page('/profile', Profile),
    page('/oauth/authorize', Consent),
  ]),
  admin.addChildren([createRoute({ getParentRoute: () => admin, path: '/admin', component: Admin })]),
  createRoute({ getParentRoute: () => root, path: '/admin/login', component: AdminLogin }),
  createRoute({
    getParentRoute: () => root,
    path: '/login',
    component: Login,
    validateSearch: (s: Record<string, unknown>): { next?: string } => ({ next: typeof s.next === 'string' ? s.next : undefined }),
  }),
])

export const router = createRouter({ routeTree, defaultPreload: 'intent' })

declare module '@tanstack/react-router' {
  interface Register {
    router: typeof router
  }
}
