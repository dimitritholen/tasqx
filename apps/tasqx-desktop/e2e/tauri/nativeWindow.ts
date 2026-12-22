import { execFileSync, type ChildProcess } from 'node:child_process';
import { env, kill } from 'node:process';

/**
 * The window of the app as Windows sees it. A page cannot press its own ×, and
 * WebDriver's "close window" ends the page without asking it, so the message
 * the window gets from a person comes from here.
 */

const NAME = 'tasqx-desktop.exe';
/** Looked up by class: Windows calls a helper of the app its main window while the real one is minimised. */
const CLASS = 'Tauri Window';

function powershell(script: string, vars: Record<string, string>): string {
  // In an environment of its own: a value never becomes part of the script.
  return execFileSync('powershell', ['-NoProfile', '-NonInteractive', '-Command', script], {
    env: { ...env, ...vars },
    encoding: 'utf8',
    timeout: 20_000,
  }).trim();
}

export interface NativeWindow {
  pid: number;
  /** Whether the app's process is still there. */
  runs: () => boolean;
}

/** The app `driver` started, found through its children: never another one that happens to run. */
export function windowOf(driver: ChildProcess): NativeWindow {
  const found = powershell(
    `$all = Get-CimInstance Win32_Process | Select-Object ProcessId, ParentProcessId, Name
     $level = @([int]$env:T_DRIVER)
     while ($level.Count -gt 0) {
       $next = @($all | Where-Object { $level -contains [int]$_.ParentProcessId })
       $app = $next | Where-Object { $_.Name -eq $env:T_NAME } | Select-Object -First 1
       if ($app) { $app.ProcessId; break }
       $level = @($next | ForEach-Object { [int]$_.ProcessId })
     }`,
    { T_DRIVER: String(driver.pid), T_NAME: NAME },
  );
  const pid = Number(found);
  if (!Number.isInteger(pid) || pid === 0) throw new Error(`no ${NAME} under tauri-driver (pid ${driver.pid})`);
  const runs = (): boolean => {
    try {
      return kill(pid, 0);
    } catch {
      return false;
    }
  };
  return { pid, runs };
}

/** Runs `then` in PowerShell with the app's window in `$window` and the Windows calls in `$user32`. */
function withWindow({ pid }: NativeWindow, then: string, vars: Record<string, string> = {}): string {
  return powershell(
    `$user32 = Add-Type -PassThru -Namespace T -Name Win -MemberDefinition '
       [DllImport("user32.dll")] public static extern bool PostMessage(IntPtr h, uint m, IntPtr w, IntPtr l);
       [DllImport("user32.dll")] public static extern bool IsIconic(IntPtr h);
       [DllImport("user32.dll")] public static extern bool SetWindowPos(IntPtr h, IntPtr after, int x, int y, int cx, int cy, uint flags);
       [DllImport("user32.dll")] public static extern bool GetWindowRect(IntPtr h, [Out] int[] r);
       [DllImport("user32.dll")] public static extern bool GetClientRect(IntPtr h, [Out] int[] r);
       [DllImport("user32.dll", CharSet = CharSet.Unicode)] public static extern IntPtr FindWindowEx(IntPtr p, IntPtr after, string type, IntPtr title);
       [DllImport("user32.dll")] public static extern uint GetWindowThreadProcessId(IntPtr h, out uint pid);'
     $window = [IntPtr]::Zero
     do {
       $window = $user32::FindWindowEx([IntPtr]::Zero, $window, $env:T_CLASS, [IntPtr]::Zero)
       if ($window -eq [IntPtr]::Zero) { throw 'the app has no window' }
       $owner = [uint32]0
       [void]$user32::GetWindowThreadProcessId($window, [ref]$owner)
     } while ($owner -ne [uint32]$env:T_PID)
     ${then}`,
    { T_PID: String(pid), T_CLASS: CLASS, ...vars },
  );
}

export const isMinimized = (window: NativeWindow): boolean => withWindow(window, '$user32::IsIconic($window)') === 'True';

/** Gives the window's content `width` by `height`, with the frame Windows draws around it on top. */
export function resize(window: NativeWindow, width: number, height: number): void {
  withWindow(
    window,
    `# Left, top, right, bottom; the inner one starts at 0, 0.
     $outer = [int[]]::new(4); $inner = [int[]]::new(4)
     [void]$user32::GetWindowRect($window, $outer); [void]$user32::GetClientRect($window, $inner)
     $width = [int]$env:T_WIDTH + $outer[2] - $outer[0] - $inner[2]
     $height = [int]$env:T_HEIGHT + $outer[3] - $outer[1] - $inner[3]
     if (-not $user32::SetWindowPos($window, [IntPtr]::Zero, 0, 0, $width, $height, 0x0016)) { throw 'not resized' }`,
    { T_WIDTH: String(width), T_HEIGHT: String(height) },
  );
}

/**
 * What a person does to the window. `close` is what the taskbar's preview and
 * a task manager send; `system` is the command that Alt+F4, the × and the
 * taskbar's menu make; `minimize` is the title bar's button.
 */
const MESSAGES = {
  close: ['0x0010', '0'],
  system: ['0x0112', '0xF060'],
  minimize: ['0x0112', '0xF020'],
} as const;

export function press(window: NativeWindow, what: keyof typeof MESSAGES): void {
  const [message, command] = MESSAGES[what];
  withWindow(
    window,
    `if (-not $user32::PostMessage($window, [uint32]$env:T_MESSAGE, [IntPtr][int]$env:T_COMMAND, [IntPtr]::Zero)) { throw 'not posted' }`,
    { T_MESSAGE: message, T_COMMAND: command },
  );
}
