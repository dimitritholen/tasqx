/** Every sheet in styles/screens/, so a guard over the data screens reads a new one too. */
const sheets = Object.values(import.meta.glob<string>('../styles/screens/*.css', { query: '?raw', import: 'default', eager: true }));

if (sheets.length === 0) throw new Error('no stylesheet in src/styles/screens');

/** Their text as one string; the order in the app is main.tsx's. */
export const screens = sheets.join('\n');
