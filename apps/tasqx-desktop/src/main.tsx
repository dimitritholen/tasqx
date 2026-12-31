import { StrictMode } from 'react';
import { createRoot } from 'react-dom/client';

import { App } from './App';
import './styles/tokens.css';
import './styles/base.css';
import './styles/components.css';
import './styles/check-field.css';
import './styles/shell.css';
import './styles/palette.css';
import './styles/rail.css';
import './styles/keystrip.css';
import './styles/step-bar.css';
import './styles/close-dialog.css';
// The data screens' sheets keep this order: of two equal rules the later one wins.
import './styles/screens/screen.css';
import './styles/screens/cards.css';
import './styles/screens/table-pane.css';
import './styles/screens/task-table.css';
import './styles/screens/selection.css';
import './styles/screens/tasks.css';
import './styles/screens/filter-bar.css';
import './styles/screens/projects.css';
import './styles/screens/inspector-panel.css';
import './styles/screens/memory.css';
import './styles/screens/graph.css';
import './styles/screens/reports.css';
import './styles/screens/chart-views.css';
import './styles/screens/notes.css';
import './styles/screens/triage.css';
import './styles/screens/sync.css';
import './styles/pane.css';
import './styles/pane-lists.css';
import './styles/pane-controls.css';
import './styles/inspector.css';
import './styles/viz.css';
import './styles/marks.css';
import './styles/dashboard.css';
import './styles/charts.css';

const root = document.getElementById('root');
if (!root) throw new Error('index.html is missing #root');

createRoot(root).render(
  <StrictMode>
    <App />
  </StrictMode>,
);
