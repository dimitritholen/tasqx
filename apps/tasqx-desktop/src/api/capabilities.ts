import type { Capabilities } from './envelope';

/** A scale to divide by: anything else says nothing. */
const scale = (value: unknown): number | null => (typeof value === 'number' && value > 0 ? value : null);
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
    urgency_full: scale(v['urgency_full']),
    default_project: text(v['default_project']),
    store: text(v['store']),
    store_id: text(v['store_id']),
  };
}
