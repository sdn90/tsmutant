import { execFileSync } from 'node:child_process';
import { createHash } from 'node:crypto';
import { existsSync, mkdirSync, writeFileSync } from 'node:fs';
import { createRequire } from 'node:module';
import { tmpdir } from 'node:os';
import { dirname, join } from 'node:path';

export interface ChildStatus {
  readonly exited: boolean;
  readonly code: number;
  readonly signal: number;
}

export interface ForkChannel {
  readonly pid: number;
  readonly fd: number;
}

export interface ForkAddon {
  readonly forkProcess: () => number;
  readonly forkWithChannel: () => ForkChannel;
  readonly waitChild: (pid: number) => ChildStatus;
  readonly reapChild: (pid: number) => ChildStatus;
  readonly killChild: (pid: number) => void;
  readonly exitNow: (code: number) => never;
}

export const forkWorkerExecArgv: readonly string[] = [
  '--single-threaded-gc',
  '--no-concurrent-recompilation',
  '--no-concurrent-sparkplug',
  '--no-wasm-async-compilation',
];

const forkAddonSource = `#include <node_api.h>
#include <uv.h>
#include <errno.h>
#include <fcntl.h>
#include <signal.h>
#include <stdlib.h>
#include <sys/socket.h>
#include <sys/wait.h>
#include <unistd.h>

static napi_value make_status(napi_env env, bool exited, int status) {
  napi_value obj;
  napi_create_object(env, &obj);
  napi_value exited_val;
  napi_get_boolean(env, exited, &exited_val);
  napi_set_named_property(env, obj, "exited", exited_val);
  int32_t code = -1;
  int32_t sig = 0;
  if (exited) {
    if (WIFEXITED(status)) code = WEXITSTATUS(status);
    if (WIFSIGNALED(status)) sig = WTERMSIG(status);
  }
  napi_value code_val;
  napi_create_int32(env, code, &code_val);
  napi_set_named_property(env, obj, "code", code_val);
  napi_value sig_val;
  napi_create_int32(env, sig, &sig_val);
  napi_set_named_property(env, obj, "signal", sig_val);
  return obj;
}

static napi_value fork_process(napi_env env, napi_callback_info info) {
  (void)info;
  uv_loop_t* loop = NULL;
  if (napi_get_uv_event_loop(env, &loop) != napi_ok || loop == NULL) {
    napi_throw_error(env, NULL, "cannot access libuv event loop");
    return NULL;
  }
  pid_t pid = fork();
  if (pid < 0) {
    napi_throw_error(env, NULL, "fork failed");
    return NULL;
  }
  if (pid == 0) {
    if (uv_loop_fork(loop) != 0) _exit(126);
  }
  napi_value result;
  napi_create_int32(env, (int32_t)pid, &result);
  return result;
}

static napi_value fork_with_channel(napi_env env, napi_callback_info info) {
  (void)info;
  uv_loop_t* loop = NULL;
  if (napi_get_uv_event_loop(env, &loop) != napi_ok || loop == NULL) {
    napi_throw_error(env, NULL, "cannot access libuv event loop");
    return NULL;
  }
  int fds[2];
  if (socketpair(AF_UNIX, SOCK_STREAM, 0, fds) != 0) {
    napi_throw_error(env, NULL, "socketpair failed");
    return NULL;
  }
  fcntl(fds[0], F_SETFD, FD_CLOEXEC);
  fcntl(fds[1], F_SETFD, FD_CLOEXEC);
  pid_t pid = fork();
  if (pid < 0) {
    close(fds[0]);
    close(fds[1]);
    napi_throw_error(env, NULL, "fork failed");
    return NULL;
  }
  int kept;
  if (pid == 0) {
    close(fds[0]);
    kept = fds[1];
    if (uv_loop_fork(loop) != 0) _exit(126);
  } else {
    close(fds[1]);
    kept = fds[0];
  }
  napi_value obj;
  napi_create_object(env, &obj);
  napi_value pid_val;
  napi_create_int32(env, (int32_t)pid, &pid_val);
  napi_set_named_property(env, obj, "pid", pid_val);
  napi_value fd_val;
  napi_create_int32(env, kept, &fd_val);
  napi_set_named_property(env, obj, "fd", fd_val);
  return obj;
}

static napi_value wait_child(napi_env env, napi_callback_info info) {
  size_t argc = 1;
  napi_value argv[1];
  napi_get_cb_info(env, info, &argc, argv, NULL, NULL);
  int32_t pid = 0;
  napi_get_value_int32(env, argv[0], &pid);
  int status = 0;
  pid_t waited = waitpid((pid_t)pid, &status, WNOHANG);
  return make_status(env, waited == (pid_t)pid, status);
}

static napi_value reap_child(napi_env env, napi_callback_info info) {
  size_t argc = 1;
  napi_value argv[1];
  napi_get_cb_info(env, info, &argc, argv, NULL, NULL);
  int32_t pid = 0;
  napi_get_value_int32(env, argv[0], &pid);
  int status = 0;
  pid_t waited;
  do {
    waited = waitpid((pid_t)pid, &status, 0);
  } while (waited < 0 && errno == EINTR);
  return make_status(env, waited == (pid_t)pid, status);
}

static napi_value kill_child(napi_env env, napi_callback_info info) {
  size_t argc = 1;
  napi_value argv[1];
  napi_get_cb_info(env, info, &argc, argv, NULL, NULL);
  int32_t pid = 0;
  napi_get_value_int32(env, argv[0], &pid);
  if (pid > 0) {
    kill((pid_t)pid, SIGKILL);
    int status = 0;
    pid_t waited;
    do {
      waited = waitpid((pid_t)pid, &status, 0);
    } while (waited < 0 && errno == EINTR);
  }
  napi_value undef;
  napi_get_undefined(env, &undef);
  return undef;
}

static napi_value exit_now(napi_env env, napi_callback_info info) {
  size_t argc = 1;
  napi_value argv[1];
  napi_get_cb_info(env, info, &argc, argv, NULL, NULL);
  int32_t code = 0;
  if (argc >= 1) napi_get_value_int32(env, argv[0], &code);
  _exit(code);
  return NULL;
}

static napi_value init(napi_env env, napi_value exports) {
  napi_property_descriptor props[] = {
    { "forkProcess", NULL, fork_process, NULL, NULL, NULL, napi_default, NULL },
    { "forkWithChannel", NULL, fork_with_channel, NULL, NULL, NULL, napi_default, NULL },
    { "waitChild", NULL, wait_child, NULL, NULL, NULL, napi_default, NULL },
    { "reapChild", NULL, reap_child, NULL, NULL, NULL, napi_default, NULL },
    { "killChild", NULL, kill_child, NULL, NULL, NULL, napi_default, NULL },
    { "exitNow", NULL, exit_now, NULL, NULL, NULL, napi_default, NULL },
  };
  napi_define_properties(env, exports, sizeof(props) / sizeof(props[0]), props);
  return exports;
}

NAPI_MODULE(NODE_GYP_MODULE_NAME, init)
`;

const require = createRequire(import.meta.url);

function findIncludeDirs(): readonly string[] {
  const execDir = dirname(process.execPath);
  const candidates = [
    join(execDir, '..', 'include', 'node'),
    join(execDir, '..', 'include'),
    '/opt/homebrew/include/node',
    '/opt/homebrew/include',
    '/usr/local/include/node',
    '/usr/local/include',
    '/usr/include/node',
    '/usr/include',
  ];
  return candidates.filter((dir) => existsSync(dir));
}

let cached: ForkAddon | null | undefined;

export function loadForkAddon(): ForkAddon | null {
  if (cached !== undefined) return cached;
  if (process.platform === 'win32') {
    cached = null;
    return null;
  }

  const override = process.env['TSMUTANT_FORK_ADDON'];
  if (override !== undefined && existsSync(override)) {
    try {
      cached = require(override) as ForkAddon;
      return cached;
    } catch {
      cached = null;
      return null;
    }
  }

  try {
    const hash = createHash('sha256')
      .update(forkAddonSource)
      .update(process.version)
      .update(process.arch)
      .digest('hex')
      .slice(0, 16);
    const cacheDir = join(tmpdir(), 'tsmutant-fork-addon');
    mkdirSync(cacheDir, { recursive: true });
    const outPath = join(cacheDir, `fork_addon_${hash}.node`);

    if (!existsSync(outPath)) {
      const tempC = join(cacheDir, `fork_addon_${hash}.c`);
      writeFileSync(tempC, forkAddonSource);
      const includes = findIncludeDirs().flatMap((dir) => ['-I', dir]);
      const args = [
        '-O2',
        '-shared',
        '-fPIC',
        ...includes,
        ...(process.platform === 'darwin' ? ['-undefined', 'dynamic_lookup'] : []),
        tempC,
        '-o',
        outPath,
      ];
      execFileSync(existsSync('/usr/bin/cc') ? '/usr/bin/cc' : 'cc', args, { stdio: 'pipe' });
    }

    cached = require(outPath) as ForkAddon;
    return cached;
  } catch {
    cached = null;
    return null;
  }
}

export function isLoopQuietForFork(): boolean {
  const active = process.getActiveResourcesInfo();
  const allowed = new Set(['TTYWrap', 'PipeWrap', 'Timeout', 'Immediate', 'SignalWrap', 'MessagePort']);
  return active.every((resource) => allowed.has(resource));
}
