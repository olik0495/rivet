// Profile pictures by id. An id always means the same picture.
import { loadPicture } from "./api";

const known = new Map<number, string>();
const asked = new Map<number, Promise<string | null>>();

export function remember(id: number, data: string): void {
  known.set(id, data);
  if (known.size > 300) known.delete(known.keys().next().value!);
}

/** The picture itself, or a promise when it still has to be fetched. That gives null when it's gone or hidden from you. */
export function picture(id: number): string | Promise<string | null> {
  const found = known.get(id);
  if (found !== undefined) return found;
  let answer = asked.get(id);
  if (!answer) {
    // When it fails, the letter stays and the next screen tries again.
    answer = loadPicture(id).then((data) => { if (data) remember(id, data); return data; }, () => null).finally(() => asked.delete(id));
    asked.set(id, answer);
  }
  return answer;
}
