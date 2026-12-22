import type { Capabilities } from './envelope';

const strings = (value: unknown): string[] => (Array.isArray(value) ? value.filter((each) => typeof each === 'string') : []);
const text = (value: unknown): string | null => (typeof value === 'string' ? value : null);

/** Fill in what a hostile or truncated capabilities result left out. */
export function toCapabilities(value: unknown): Capabilities {
  const v = (typeof value === 'object' && value !== null ? value : {}) as Record<string, unknown>;
  const params = v['params'];
  return {
    api: text(v['api']) ?? '',
    methods: strings(v['methods']),
    params: typeof params === 'object' && params !== null ? (params as Record<string, string[]>) : {},
    features: strings(v['features']),
    default_project: text(v['default_project']),
    store: text(v['store']),
    store_id: text(v['store_id']),
  };
}
