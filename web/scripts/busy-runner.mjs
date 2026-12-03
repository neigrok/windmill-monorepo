// Preload that runs this machine's browser tests as a busy CI runner would: WM_SCHEDULER_DELAY=ms delays every page's MessageChannel messages, WM_CPU_THROTTLE=n slows Chromium n times.
import playwright from 'playwright';

const schedulerDelay = Number(process.env.WM_SCHEDULER_DELAY ?? 0);
const cpuThrottle = Number(process.env.WM_CPU_THROTTLE ?? 1);
if (!Number.isFinite(schedulerDelay) || schedulerDelay < 0) throw new TypeError('WM_SCHEDULER_DELAY is a number of milliseconds, 0 or more');
if (!Number.isFinite(cpuThrottle) || cpuThrottle < 1) throw new TypeError('WM_CPU_THROTTLE is a slowdown factor, 1 or more');

const lateMessages = `(() => {
  const later = window.setTimeout.bind(window);
  const Native = window.MessageChannel;
  window.MessageChannel = class extends Native {
    constructor() {
      super();
      for (const port of [this.port1, this.port2]) {
        const post = port.postMessage.bind(port);
        port.postMessage = (...message) => { later(() => post(...message), ${schedulerDelay}); };
      }
    }
  };
})();`;

for (const type of [playwright.chromium, playwright.webkit]) {
  const launch = type.launch.bind(type);
  type.launch = async (...launchOptions) => {
    const browser = await launch(...launchOptions);
    const newContext = browser.newContext.bind(browser);
    browser.newContext = async (...contextOptions) => {
      const context = await newContext(...contextOptions);
      if (schedulerDelay > 0) await context.addInitScript(lateMessages);
      if (cpuThrottle > 1 && type === playwright.chromium) {
        const newPage = context.newPage.bind(context);
        context.newPage = async (...pageOptions) => {
          const page = await newPage(...pageOptions);
          await (await context.newCDPSession(page)).send('Emulation.setCPUThrottlingRate', { rate: cpuThrottle });
          return page;
        };
      }
      return context;
    };
    return browser;
  };
}
