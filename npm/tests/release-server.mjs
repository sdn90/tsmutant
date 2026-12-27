import { readFileSync } from 'node:fs';
import path from 'node:path';

globalThis.fetch = async (url) => {
  try {
    return new Response(readFileSync(path.join(process.env.RELEASE_FILES, path.basename(url))));
  } catch {
    return new Response(null, { status: Number(process.env.MISSING_FILE_STATUS ?? 404) });
  }
};
