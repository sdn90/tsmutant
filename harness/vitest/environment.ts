import { readFileSync } from 'node:fs';

const environmentComment = /@(?:vitest|jest)-environment\s+([\w-]+)\b/;

const requestedEnvironment = (specPath: string): string | undefined =>
  environmentComment.exec(readFileSync(specPath, 'utf8'))?.[1];

export function environmentRefusal(
  specPath: string,
  projectEnvironment: string,
): string | undefined {
  const environment = requestedEnvironment(specPath) ?? projectEnvironment;
  return environment === 'node' ? undefined : `test environment ${environment}`;
}
