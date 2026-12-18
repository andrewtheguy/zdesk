// What the automatic clipboard sync knows of the two clipboards, so it neither
// bounces a value back to where it came from nor sends one that would overwrite
// a newer copy, while still letting the same text through when it has been
// copied again.
//
// Neither clipboard says when it changed. The remote's arrives as a push
// whenever it changes; the browser's is only read, when the page gains focus. So
// the sync keeps what each holds, as far as this page knows, and decides by text:
//
// - `remote` is the remote's last push, or the last value sent to it, by the sync
//   or the Clipboard panel's Send. A push equal to it is the remote echoing what
//   it was sent (some VNC servers do, and a Mac's pasteboard reports the write),
//   or the same copy again, and is not written to this browser's clipboard.
// - `browser` is the last value read from this browser's clipboard, or the last
//   this page wrote to it: a remote copy, or the Clipboard panel's Copy. A value
//   read on focus goes to the remote only when it differs from that, which is
//   when something was copied here, and is not already the remote's. A Send from
//   the panel changes only `remote`, since it puts nothing on this browser's
//   clipboard. So `browser`, copied here again, is held back: a fresh copy cannot
//   be told from the same text still there, and stale text would overwrite what
//   the remote holds now. That matters once the remote's clipboard has changed
//   since, as after the browser refused to write a remote copy (`browser` then
//   keeps the old value) or after a Send from the panel.
//
// A read can take a while, as long as a Paste prompt stays up, and either
// clipboard can change before it resolves. So each read starts with a ticket,
// handed back with its text: the count of changes so far, and the read's own
// number. A read that began before a change is dropped unrecorded, since it may
// be the clipboard as it was, and would send old text over the new; so is one
// older than a read already taken, which saw the clipboard later. Of two reads
// that overlap, the newer is taken whichever finishes first.
export type ReadTicket = { changes: number; read: number };

export class ClipboardSync {
  private remote: string | null = null;
  private browser: string | null = null;
  private changes = 0;
  private started = 0;
  private taken = 0;
  private sessions = 0;

  // Taken as a read of this browser's clipboard begins, for `read`.
  startRead(): ReadTicket {
    this.started++;
    return { changes: this.changes, read: this.started };
  }

  // A push of the remote's clipboard: whether to write it to this browser's.
  received(text: string): boolean {
    if (text !== this.remote) {
      this.changes++;
    }
    if (text === "") {
      // A non-text or refused copy: nothing to write, and writing "" would
      // clear this browser's clipboard. Recorded all the same: the remote's
      // clipboard has changed, so its old value, pushed again, was copied again.
      this.remote = "";
      return false;
    }
    const fresh = text !== this.remote;
    this.remote = text;
    return fresh;
  }

  // Taken as a write to this browser's clipboard begins: a remote copy written by
  // the sync, or the Clipboard panel's Copy. What it returns is called once the
  // write succeeds, and records it unless the connection has been reset since:
  // the next one starts with nothing remembered.
  startWrite(): (text: string) => void {
    const session = this.sessions;
    return (text) => {
      if (session === this.sessions) {
        this.written(text);
      }
    };
  }

  // This page put `text` on this browser's clipboard.
  written(text: string): void {
    this.changes++;
    this.browser = text;
  }

  // Text read from this browser's clipboard on focus: whether to send it. A
  // `true` records it as sent. Every value read is recorded, the empty one (an
  // image or nothing copied) and one over the transfer limit (`fits` false)
  // included, though neither is sent: seeing it shows the clipboard has changed,
  // so the value before it, read again, has been copied again. One over the
  // limit is recorded as unknown rather than kept, since it can be megabytes.
  // `ticket` is the one `startRead` gave as the read began; when anything has
  // changed since, or a newer read has been taken, the read is dropped and
  // nothing is recorded.
  read(text: string, fits = true, ticket = this.startRead()): boolean {
    if (ticket.changes !== this.changes || ticket.read < this.taken) {
      return false;
    }
    this.taken = ticket.read;
    if (!fits) {
      this.browser = null;
      return false;
    }
    if (text === this.browser) {
      return false;
    }
    this.browser = text;
    if (text === "" || text === this.remote) {
      return false;
    }
    this.remote = text;
    return true;
  }

  // The Clipboard panel's Send: the remote now holds `text`; this browser's
  // clipboard is as it was.
  sent(text: string): void {
    this.changes++;
    this.remote = text;
  }

  // The connection went away: the next one starts with nothing remembered.
  reset(): void {
    this.sessions++;
    this.changes++; // not back to 0, so a read from before still differs
    this.remote = null;
    this.browser = null;
  }
}
