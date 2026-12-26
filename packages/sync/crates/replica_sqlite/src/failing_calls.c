// The disk of a test that is ill. Loaded into the test's process, it stands before the system's own calls and fails those that write or sync the log of a store or the log's index, while a file beside either says so:
// `<log>.no-sync`: no sync of the log succeeds, though what was written is there.
// `<log>.no-next-sync`: the next one fails, and takes the file away.
// `<log>.room`, `<index>.room`: the file may be written as far as this one is long, and a write past it leaves what fits.
#define _GNU_SOURCE
#include <errno.h>
#include <fcntl.h>
#include <limits.h>
#include <stdio.h>
#include <string.h>
#include <sys/stat.h>
#include <sys/syscall.h>
#include <unistd.h>

#ifdef __APPLE__
#define SYSTEMS(name, ...) name(__VA_ARGS__)
#define OURS(name) ours_##name
#define STANDS_BEFORE(name) \
  __attribute__((used, section("__DATA,__interpose"))) static const void *before_##name[2] = {(const void *)ours_##name, (const void *)name};
#else
#define SYSTEMS(name, ...) syscall(SYS_##name, __VA_ARGS__)
#define OURS(name) name
#define STANDS_BEFORE(name)
#endif

// Whether the open file is a log or its index, and a file with this ending stands beside it.
static int stands_beside(int fd, const char *ending, char path[PATH_MAX + 32], struct stat *found) {
#ifdef __APPLE__
  if (fcntl(fd, F_GETPATH, path) == -1) return 0;
#else
  char link[64];
  snprintf(link, sizeof link, "/proc/self/fd/%d", fd);
  ssize_t read = readlink(link, path, PATH_MAX);
  if (read < 0) return 0;
  path[read] = 0;
#endif
  size_t length = strlen(path);
  if (length < 4 || (strcmp(path + length - 4, "-wal") != 0 && strcmp(path + length - 4, "-shm") != 0)) return 0;

  strcat(path, ending);
  return stat(path, found) == 0;
}

static int sync_fails(int fd) {
  char path[PATH_MAX + 32];
  struct stat found;
  int once = stands_beside(fd, ".no-next-sync", path, &found);
  if (once) unlink(path);
  if (!once && !stands_beside(fd, ".no-sync", path, &found)) return 0;

  errno = EIO;
  return 1;
}

// How many of the bytes fit where they are to be written, or -1 where none does.
static ssize_t fitting(int fd, size_t size, off_t at) {
  char path[PATH_MAX + 32];
  struct stat room;
  if (!stands_beside(fd, ".room", path, &room) || at + (off_t)size <= room.st_size) return (ssize_t)size;
  if (at < room.st_size) return (ssize_t)(room.st_size - at);

  errno = ENOSPC;
  return -1;
}

int OURS(fsync)(int fd) { return sync_fails(fd) ? -1 : (int)SYSTEMS(fsync, fd); }
STANDS_BEFORE(fsync)

ssize_t OURS(write)(int fd, const void *bytes, size_t size) {
  ssize_t fits = fitting(fd, size, lseek(fd, 0, SEEK_CUR));
  return fits < 0 ? fits : SYSTEMS(write, fd, bytes, (size_t)fits);
}
STANDS_BEFORE(write)

#ifdef __APPLE__
ssize_t ours_pwrite(int fd, const void *bytes, size_t size, off_t at) {
  ssize_t fits = fitting(fd, size, at);
  return fits < 0 ? fits : pwrite(fd, bytes, (size_t)fits, at);
}
STANDS_BEFORE(pwrite)
#else
int fdatasync(int fd) { return sync_fails(fd) ? -1 : (int)SYSTEMS(fdatasync, fd); }

ssize_t pwrite64(int fd, const void *bytes, size_t size, off64_t at) {
  ssize_t fits = fitting(fd, size, at);
  return fits < 0 ? fits : SYSTEMS(pwrite64, fd, bytes, (size_t)fits, at);
}
#endif
