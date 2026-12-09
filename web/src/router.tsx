import { createRootRoute, createRoute, createRouter, lazyRouteComponent, Outlet, redirect, type RouteComponent } from '@tanstack/react-router'
import { queryClient, sessionQuery, setupQuery, view } from './api'
import { filters } from './fields'
import { thisMonth } from './i18n'
import { Consent } from './pages/consent'
import { Login } from './pages/login'
import { Shell } from './shell'

// The other pages load when first visited: sign-in does not wait for the charts or the calendar.
const Admin = lazyRouteComponent(() => import('./pages/admin'), 'Admin')
const Setup = lazyRouteComponent(() => import('./pages/admin'), 'Setup')
const Balance = lazyRouteComponent(() => import('./pages/balance'), 'Balance')
const Card = lazyRouteComponent(() => import('./pages/cards'), 'Card')
const Cards = lazyRouteComponent(() => import('./pages/cards'), 'Cards')
const Fixed = lazyRouteComponent(() => import('./pages/fixed'), 'Fixed')
const Home = lazyRouteComponent(() => import('./pages/home'), 'Home')
const Pots = lazyRouteComponent(() => import('./pages/pots'), 'Pots')
const Profile = lazyRouteComponent(() => import('./pages/profile'), 'Profile')
const Shopping = lazyRouteComponent(() => import('./pages/shopping'), 'Shopping')
const ShoppingList = lazyRouteComponent(() => import('./pages/shopping'), 'ShoppingList')
const Transactions = lazyRouteComponent(() => import('./pages/transactions'), 'Transactions')
const Wishes = lazyRouteComponent(() => import('./pages/wishes'), 'Wishes')

const root = createRootRoute({
  // A fresh app goes straight to making its admin.
  beforeLoad: async ({ location }) => {
    const { needed } = await queryClient.ensureQueryData(setupQuery)
    if (needed && location.pathname !== '/admin/setup') throw redirect({ to: '/admin/setup' })
  },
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

/** The admin area: a signed-in admin. */
const admin = createRoute({
  getParentRoute: () => root,
  id: 'admin',
  beforeLoad: async () => {
    const s = await queryClient.ensureQueryData(sessionQuery)
    if (!s) throw redirect({ to: '/login', search: { next: here() } })
    if (!s.user.admin) throw redirect({ to: '/' })
  },
  component: Outlet,
})

const page = (path: string, component: RouteComponent) =>
  createRoute({ getParentRoute: () => user, path, component, validateSearch: filters })

const routeTree = root.addChildren([
  user.addChildren([
    createRoute({
      getParentRoute: () => user,
      path: '/',
      component: Home,
      validateSearch: filters,
      // the month's numbers load alongside the page's code
      loaderDeps: ({ search }) => ({ month: search.month }),
      loader: ({ deps }) => {
        const month = deps.month ?? thisMonth()
        void queryClient.prefetchQuery(view('overview', month))
        void queryClient.prefetchQuery(view('report', month))
      },
    }),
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
  createRoute({
    getParentRoute: () => root,
    path: '/admin/setup',
    beforeLoad: async () => {
      if (!(await queryClient.ensureQueryData(setupQuery)).needed) throw redirect({ to: '/admin' })
    },
    component: Setup,
  }),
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
