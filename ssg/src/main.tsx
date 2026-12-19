import { QueryClientProvider } from '@tanstack/react-query'
import { createClient } from './shared/api/query'
import { LiveContext, useLiveSession } from './shared/api/live'
import { useState } from 'react'
import { createRoot } from 'react-dom/client'
import { App } from './app/App'
import DesktopCloseDialog from './app/DesktopCloseDialog'
import { UpdateDialog } from './features/settings/UpdateDialog'
import { useUpdates } from './features/settings/updates'
import AuthGate from './features/auth/AuthGate'
import { initializeDesktop } from './shared/desktop'
import { initializeTheme } from './shared/ui/ThemeSwitcher'
import './shared/styles/base.css'
import './shared/styles/components.css'
import './features/instances/instances.css'
import './features/creation/controls.css'
import './features/models/workflow-files.css'
import './app/workspace.css'
import './shared/styles/themes.css'
import './shared/styles/storybook.css'
import './shared/styles/journal.css'
import './shared/styles/space.css'
import './app/desktop.css'

// The desktop menu is also available before sign-in.
function SignedOutUpdates() {
  const updates = useUpdates()
  return <UpdateDialog updates={updates} />
}

function Workspace({ session }: { session?: React.ComponentProps<typeof App> }) {
  const [client] = useState(createClient)
  const live = useLiveSession()
  return (
    <QueryClientProvider client={client}>
      {session ? <LiveContext.Provider value={live}><App {...session} /></LiveContext.Provider> : <SignedOutUpdates />}
    </QueryClientProvider>
  )
}

const container = document.getElementById('root')
if (container) {
  initializeDesktop()
  initializeTheme()
  createRoot(container).render(
    <>
      <AuthGate signedOutContent={window.__SKIFF_DESKTOP__ && <Workspace />}>
        {session => <Workspace session={session} />}
      </AuthGate>
      {window.__SKIFF_DESKTOP__ && <DesktopCloseDialog />}
    </>,
  )
}
