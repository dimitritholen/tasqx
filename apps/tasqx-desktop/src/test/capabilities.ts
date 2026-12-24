import type { Capabilities } from '../api/envelope';

/** What the daemon publishes for the six methods #691 reads (dispatch.rs). */
export const SCRIPTED_CAPABILITIES: Capabilities = {
  api: '1',
  methods: ['core.capabilities', 'project.list', 'task.list', 'task.get', 'report.summary', 'event.list'],
  params: {
    'core.capabilities': [],
    'project.list': ['include_archived'],
    'task.list': ['filter', 'sort', 'limit', 'offset', 'fields'],
    'task.get': ['ref', 'annotations_limit', 'annotations_offset', 'max_body_bytes', 'explain'],
    'report.summary': ['group_by', 'filter', 'metrics', 'all', 'since', 'until'],
    'event.list': ['limit', 'ref', 'entity', 'from', 'statuses'],
  },
  features: [],
  urgency_full: 12,
  default_project: null,
  store: '/tmp/scripted/tasks.db',
  store_id: 'scripted-store',
};

/** `SCRIPTED_CAPABILITIES` plus the Memory Explorer's methods (#692). */
export const MEMORY_CAPABILITIES: Capabilities = {
  ...SCRIPTED_CAPABILITIES,
  methods: [
    ...SCRIPTED_CAPABILITIES.methods,
    'memory.search',
    'memory.list',
    'memory.get',
    'memory.add',
    'memory.remove',
    'annotation.add',
    'annotation.remove',
    'link.list',
  ],
  params: {
    ...SCRIPTED_CAPABILITIES.params,
    'memory.search': ['query', 'limit', 'scope', 'raw', 'project', 'include_unscoped'],
    'memory.list': ['limit', 'offset', 'project', 'standing'],
    'memory.get': ['id'],
    'memory.add': ['title', 'body', 'source', 'project', 'standing'],
    'memory.remove': ['id'],
    'annotation.add': ['ref', 'body'],
    'annotation.remove': ['ref', 'annotation_id'],
    'link.list': ['ref', 'relation', 'limit', 'offset'],
  },
};

/** The Memory Explorer with a daemon that edits docs and reads files itself (D357). */
export const MEMORY_FILES_CAPABILITIES: Capabilities = {
  ...MEMORY_CAPABILITIES,
  methods: [...MEMORY_CAPABILITIES.methods, 'memory.update', 'memory.import', 'memory.refresh'],
  params: {
    ...MEMORY_CAPABILITIES.params,
    'memory.get': ['id', 'workdir', 'max_body_bytes', 'body_offset'],
    'memory.update': ['id', 'title', 'body', 'source', 'project', 'standing', 'expected_rev'],
    'memory.import': ['docs', 'path', 'project'],
    'memory.refresh': ['dry_run', 'id'],
  },
};

/** `SCRIPTED_CAPABILITIES` plus the Notes screen's methods (D241, #928; dispatch/params). */
export const NOTE_CAPABILITIES: Capabilities = {
  ...SCRIPTED_CAPABILITIES,
  methods: [...SCRIPTED_CAPABILITIES.methods, 'note.add', 'note.list', 'note.get', 'note.update', 'note.remove', 'note.promote'],
  params: {
    ...SCRIPTED_CAPABILITIES.params,
    'note.add': ['body', 'project'],
    'note.list': ['status', 'links', 'query', 'project', 'limit', 'offset'],
    'note.get': ['id'],
    'note.update': ['id', 'body', 'project', 'status', 'expected_rev'],
    'note.remove': ['id'],
    'note.promote': ['id', 'to', 'title', 'expected_rev'],
  },
};

/** `MEMORY_CAPABILITIES` plus the graph's methods (#693). */
export const GRAPH_CAPABILITIES: Capabilities = {
  ...MEMORY_CAPABILITIES,
  methods: [...MEMORY_CAPABILITIES.methods, 'graph.query', 'link.add'],
  params: {
    ...MEMORY_CAPABILITIES.params,
    'graph.query': [
      'root',
      'select',
      'depth',
      'node_types',
      'relation_types',
      'project',
      'status',
      'tags',
      'modified_after',
      'modified_before',
      'include_inferred',
      'max_nodes',
      'max_edges',
    ],
    'link.add': ['from', 'to', 'relation', 'metadata', 'expected_rev'],
  },
};

/** `SCRIPTED_CAPABILITIES` plus the task writes the inspector offers (#694). */
export const EDIT_CAPABILITIES: Capabilities = {
  ...SCRIPTED_CAPABILITIES,
  methods: [
    ...SCRIPTED_CAPABILITIES.methods,
    'task.add',
    'task.modify',
    'task.start',
    'task.stop',
    'task.done',
    'task.reopen',
    'task.cancel',
    'check.add',
    'check.set',
    'check.remove',
    'dependency.add',
    'dependency.remove',
    'link.add',
    'link.remove',
    'annotation.add',
    'annotation.update',
    'annotation.move',
    'annotation.remove',
    'tag.add',
    'tag.remove',
  ],
  params: {
    ...SCRIPTED_CAPABILITIES.params,
    'task.add': ['title', 'project', 'priority', 'due', 'tags'],
    'task.modify': ['ref', 'set', 'expected_rev'],
    'task.start': ['ref', 'expected_rev', 'force_claim'],
    'task.stop': ['ref', 'expected_rev', 'force_claim'],
    'task.done': ['ref', 'expected_rev', 'force_claim'],
    'task.reopen': ['ref', 'expected_rev'],
    'task.cancel': ['ref', 'expected_rev', 'actor', 'force_claim'],
    'check.add': ['ref', 'body'],
    'check.set': ['ref', 'check_id', 'position', 'state', 'evidence', 'expected_rev'],
    'check.remove': ['ref', 'check_id', 'expected_rev'],
    'dependency.add': ['ref', 'depends_on'],
    'dependency.remove': ['ref', 'depends_on', 'expected_rev'],
    'link.add': ['from', 'to', 'relation', 'metadata', 'expected_rev'],
    'link.remove': ['id'],
    'annotation.add': ['ref', 'body'],
    'annotation.update': ['ref', 'annotation_id', 'body', 'expected_rev'],
    'annotation.move': ['ref', 'annotation_id', 'to'],
    'annotation.remove': ['ref', 'annotation_id', 'expected_rev'],
    'tag.add': ['ref', 'tags'],
    'tag.remove': ['ref', 'tags'],
  },
};

/** `SCRIPTED_CAPABILITIES` plus the writes of the Projects screen (#106). */
export const PROJECT_CAPABILITIES: Capabilities = {
  ...SCRIPTED_CAPABILITIES,
  methods: [...SCRIPTED_CAPABILITIES.methods, 'project.create', 'project.use', 'project.archive', 'project.unarchive'],
  params: {
    ...SCRIPTED_CAPABILITIES.params,
    'project.create': ['name', 'description'],
    'project.use': ['name'],
    'project.archive': ['name'],
    'project.unarchive': ['name'],
  },
};
