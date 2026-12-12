// The pointer on Talk, from its touch to its lift (journal-talk.md D-6, §7, §11): a tap until it is still down at HOLD_MIN, then a
// hold, which locks once it has risen LOCK_TRAVEL above its touch. Only upward travel counts, and a lock stays locked. The lift of a
// hold that has not locked ends the take; a tap's and a lock's leave it running hands-free, and so does a hold's while the browser
// asks for the microphone, which goes on as a tap (D-6). A browser that does not let audio start while the pointer is still down
// takes the touch as a tap, pressed when it lifts, with no hold. A key and a screen reader's click press as a tap and never reach the
// finger.

export class TalkFinger {
  static holdMin = 500;
  static lockTravel = 54;

  // A touch at `y` on Talk: pressed now where the browser lets audio start while the pointer is down, else when it lifts.
  constructor({ driver, y, clock = globalThis, held = () => {} }) {
    Object.assign(this, { driver, y, clock });
    this.press = 'tap';
    // How far the pointer has risen toward the lock, from none to LOCK_TRAVEL.
    this.rise = 0;
    this.holds = driver.touched();
    this.timer = null;
    if (!this.holds) return;
    driver.press({ touched: true });
    this.timer = clock.setTimeout(() => {
      this.timer = null;
      this.press = 'hold';
      driver.pressed('hold');
      held();
    }, TalkFinger.holdMin);
  }

  // The pointer at `y`: whether that locked the hold.
  moved(y) {
    if (this.press !== 'hold') return false;
    this.rise = Math.min(TalkFinger.lockTravel, Math.max(0, this.y - y));
    if (this.rise < TalkFinger.lockTravel) return false;
    this.press = 'lock';
    this.driver.pressed('lock');
    return true;
  }

  // The pointer let go of Talk: a tap that waited for its lift presses now, and a hold that has not locked ends its take as Stop
  // does, which a take that already ended, or a press already refused, does not hear. While the browser asks for the microphone, the
  // hold goes on as a tapped take, hands-free until Stop.
  lifted() {
    this.letGo();
    if (!this.holds) {
      this.driver.press({ touched: true });
      return;
    }
    if (this.press !== 'hold') return;
    if (this.driver.getSnapshot().asking) {
      this.driver.pressed('tap');
      return;
    }
    this.driver.end();
  }

  // The browser took the touch, or Talk left the page under it: a tap that waited for its lift presses nothing, and a hold ends as a
  // lift ends it.
  taken() {
    if (!this.holds) {
      this.letGo();
      return;
    }
    this.lifted();
  }

  letGo() {
    if (this.timer !== null) this.clock.clearTimeout(this.timer);
    this.timer = null;
  }
}
