import { StrictMode } from 'react';
import { createRoot } from 'react-dom/client';

import { App, bootApp, whenReadsAreOut } from './App';
import { currentLayout } from './shell/layout';
import { applyTheme, currentTheme } from './shell/theme';
import './styles/tokens.css';
import './styles/base.css';
import './styles/components.css';
import './styles/shell.css';
import './styles/screens.css';

const root = document.getElementById('root');
if (!root) throw new Error('index.html is missing #root');

// The frame index.html paints takes the reader's theme and sidebar before
// its first paint, so React's shell replaces it without a flash.
applyTheme(currentTheme());
root.querySelector('.boot-frame')?.setAttribute('data-rail', String(currentLayout().sidebarCollapsed));

// Connect first, and lay the shell out once the baseline's reads are in
// flight, so the daemon answers them while the shell renders (D307).
const { controller, store } = bootApp();

void whenReadsAreOut(controller, store, 50).then(() => {
  createRoot(root).render(
    <StrictMode>
      <App controller={controller} store={store} started />
    </StrictMode>,
  );
});
