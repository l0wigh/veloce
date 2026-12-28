// Whether the server has a public address. Only a pairing link says it (as in
// `AddDevice`); the code made here is never shown and expires by itself.
import { client, session } from "../../../lib/stores";
import { publicLink } from "./logic";

/** One answer per connection: a new `server.hello` asks again. */
const known = new WeakMap<object, boolean>();

export async function publicAddress(): Promise<boolean> {
  if (publicLink(location.href)) return true;
  const info = session.info!;
  let found = known.get(info);
  if (found === undefined) {
    found = publicLink((await client.call("pairing.create")).url);
    known.set(info, found);
  }
  return found;
}
