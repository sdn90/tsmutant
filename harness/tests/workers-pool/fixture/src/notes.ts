export async function addNote(notes: KVNamespace, text: string): Promise<number> {
  const { keys } = await notes.list();
  const number = keys.length + 1;
  await notes.put(`note-${number}`, text);
  return number;
}
