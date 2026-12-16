// What a paste or a drag brings.

export const carriesFiles = (data: DataTransfer | null) => !!data?.types.includes("Files");

/** The files to attach. Text copied with a picture of itself is pasted as text. */
export function pasted(data: DataTransfer | null): File[] {
  const files = [...(data?.files ?? [])];
  const text = data?.getData("text/plain").trim();
  // A copied file may come with its name or path as text.
  const names = text?.split(/\r?\n/).every((l) => files.some((f) => l.endsWith(f.name)));
  return !text || names ? files : [];
}
