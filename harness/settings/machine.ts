export const machine = (): object => {
  const { versions, platform, arch, execPath } = process;
  const { locale, timeZone } = Intl.DateTimeFormat().resolvedOptions();
  return { versions, platform, arch, execPath, locale, timeZone };
};
