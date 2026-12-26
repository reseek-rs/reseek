import { api, byUser } from "#lib/api/client.js";
import { call } from "#lib/request.js";

/** The page's one dialog that sends the user's files to another user: what it sends, while open */
class Sending {
  files = $state.raw<string[]>([]);
  open = $state(false);

  /** Asks whom to send `files` to, each a path as other users see it in the user's shares */
  ask(files: string[]) {
    this.files = files;
    this.open = true;
  }
}

export const sending = new Sending();

/** Offers `files` to `username`, queued as uploads they did not ask for */
export const sendFiles = (username: string, files: string[]) =>
  call(() =>
    api.POST("/api/v0/transfers/uploads/{username}", {
      params: byUser(username),
      body: { files }
    })
  );
