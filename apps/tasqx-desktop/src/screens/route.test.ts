import { NO_PREFILL, prefillOf, routeStateOf, screenRouteState, toggleSort } from './route';

describe('routeStateOf', () => {
  it('reads filter, sort, page and selection out of the query', () => {
    expect(routeStateOf({ filter: 'project:tasqx', sort: '-due', page: '2', sel: '7' })).toEqual({
      filter: 'project:tasqx',
      sort: ['-due'],
      page: 2,
      sel: 7,
    });
  });

  it('falls back to the working set and ignores a sort key the engine has not got', () => {
    expect(routeStateOf({})).toEqual({ filter: '@working', sort: ['-urgency'], page: 0, sel: null });
    expect(routeStateOf({ sort: 'colour' }).sort).toEqual(['-urgency']);
    expect(routeStateOf({ page: 'x', sel: '-1' })).toMatchObject({ page: 0, sel: null });
  });

  it('lets a screen fix what the query may not decide', () => {
    const route = routeStateOf({ filter: 'status:done', page: '4', sel: '3' }, { filter: '@working', page: 0 });
    expect(route).toEqual({ filter: '@working', sort: ['-urgency'], page: 0, sel: 3 });
  });
});

describe('toggleSort', () => {
  it('flips the direction of the key already sorted on', () => {
    expect(toggleSort(['title'], 'title')).toBe('-title');
    expect(toggleSort(['-title'], 'title')).toBe('title');
  });

  it('starts a new key the way it is most often read', () => {
    expect(toggleSort(['-urgency'], 'title')).toBe('title');
    expect(toggleSort(['title'], 'urgency')).toBe('-urgency');
    expect(toggleSort(['title'], 'modified')).toBe('-modified');
  });
});

describe('screenRouteState', () => {
  it('is the Tasks query, the dashboard’s fixed working page, and nothing for a screen that reads no rows', () => {
    expect(screenRouteState({ screen: 'tasks', query: { filter: 'project:beta', page: '1' } })).toMatchObject({
      filter: 'project:beta',
      page: 1,
    });
    expect(screenRouteState({ screen: 'dashboard', query: { filter: 'x', page: '3', sort: '-due' } })).toEqual({
      filter: '@working',
      sort: ['-due'],
      page: 0,
      sel: null,
    });
    expect(screenRouteState({ screen: 'notes', query: {} })).toBeNull();
  });

  it('leaves the keys that an older daemon refuses to Tasks, which has the menu that knows', () => {
    for (const sort of ['project', '-status']) {
      expect(screenRouteState({ screen: 'dashboard', query: { sort } })?.sort).toEqual(['-urgency']);
      expect(screenRouteState({ screen: 'tasks', query: { sort } })?.sort).toEqual([sort]);
    }
  });
});

describe('prefillOf', () => {
  it('takes one explicit project and the plus-tags, and nothing else (D307)', () => {
    expect(prefillOf('@working project:mobile +a11y due.before:today')).toEqual({ project: 'mobile', tags: ['a11y'] });
    expect(prefillOf('proj:mobile +a11y')).toEqual({ project: 'mobile', tags: ['a11y'] });
    expect(prefillOf('+a +b -c')).toEqual({ project: undefined, tags: ['a', 'b'] });
    // Two projects, or a project test that is not equality, name no project.
    expect(prefillOf('project:a project:b')).toEqual({ project: undefined, tags: [] });
    expect(prefillOf('project:a proj:b')).toEqual({ project: undefined, tags: [] });
    expect(prefillOf('project.not:a project.has:b')).toEqual({ project: undefined, tags: [] });
    expect(prefillOf('status:done priority:H')).toEqual({ project: undefined, tags: [] });
  });

  it('prefills only a plain conjunction: and joins terms, and quotes, groups or or skip it (D307)', () => {
    // Codex review round 2, finding 4: project:"Home Renovation" +a11y opened
    // the form on project "Home; a split on spaces also took words inside
    // quoted title text for tags, and merged independent or branches.
    expect(prefillOf('project:mobile and +a11y AND +ux')).toEqual({ project: 'mobile', tags: ['a11y', 'ux'] });
    expect(prefillOf('project:"Home Renovation" +a11y')).toEqual(NO_PREFILL);
    expect(prefillOf('"ship +urgent fix" project:web')).toEqual(NO_PREFILL);
    expect(prefillOf('project:web or +urgent')).toEqual(NO_PREFILL);
    expect(prefillOf('project:web OR project:mobile')).toEqual(NO_PREFILL);
    expect(prefillOf('(project:web +a) or +b')).toEqual(NO_PREFILL);
    expect(prefillOf('-urgent project:web')).toEqual({ project: 'web', tags: [] });
  });
});
