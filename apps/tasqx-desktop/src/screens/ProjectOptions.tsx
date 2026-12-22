import { liveProjects } from '../state/projects';
import { useStore } from '../state/store';

/** The projects to choose from in a `<select>`: those in rotation. */
export function ProjectOptions() {
  const { state } = useStore();
  return liveProjects(state.projects.data).map(({ id, name }) => (
    <option value={name} key={id}>
      {name}
    </option>
  ));
}
