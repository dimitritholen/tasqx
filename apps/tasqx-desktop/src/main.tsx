import { StrictMode } from 'react';
import { createRoot } from 'react-dom/client';

import { App } from './App';
import './styles/tokens.css';
import './styles/base.css';
import './styles/components.css';
import './styles/shell.css';
import './styles/keystrip.css';
import './styles/screens.css';
import './styles/viz.css';
import './styles/marks.css';
import './styles/dashboard.css';
import './styles/charts.css';
import './styles/pane.css';
import './styles/pane-lists.css';
import './styles/pane-controls.css';
import './styles/inspector.css';

const root = document.getElementById('root');
if (!root) throw new Error('index.html is missing #root');

createRoot(root).render(
  <StrictMode>
    <App />
  </StrictMode>,
);
