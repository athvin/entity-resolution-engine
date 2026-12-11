export function linkToken(): string | undefined {
  const value = window.location.pathname.split("/")[2];
  if (value === undefined) return undefined;
  try {
    return decodeURIComponent(value);
  } catch {
    return value;
  }
}
