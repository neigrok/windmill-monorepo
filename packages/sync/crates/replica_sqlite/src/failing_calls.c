// The disk of a test that is ill. Loaded into the test's process, it stands before the system's own calls and fails those that write a store, its log or the log's index, or sync the log, while a file beside one of them says so:
// `<log>.no-sync`: no sync of the log succeeds, though what was written is there.
// `<log>.no-next-sync`: the next one fails, and takes the file away.
// `<log>.no-return`: the process is killed where it would sync the log.
// `<log>.room`, `<index>.room`: the file may be written as far as this one is long, and a write past it leaves what fits.
// `<store>.writes`: the store takes as many writes as this one is long, and no more.
// `<log>.disk` holds what of the log is on the disk, where one stands, and `<log>.dirty` names what was written since the last sync. A sync brings that to the disk. One that fails brings none of it, and the system takes it for written from then on.
#define _GNU_SOURCE
#include <errno.h>
#include <fcntl.h>
#include <limits.h>
#include <signal.h>
#include <stdarg.h>
#include <stdio.h>
#include <stdlib.h>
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

typedef char Path[PATH_MAX + 32];

// What one write left that no sync has brought to the disk.
struct dirty {
  off_t at;
  size_t size;
};

static int ends_in(const char *path, const char *ending) {
  size_t length = strlen(path), ends = strlen(ending);
  return length >= ends && strcmp(path + length - ends, ending) == 0;
}

// Whether the open file is a store, its log or the log's index, and a file with this ending stands beside it.
static int stands_beside(int fd, const char *ending, Path path, struct stat *found) {
#ifdef __APPLE__
  if (fcntl(fd, F_GETPATH, path) == -1) return 0;
#else
  char link[64];
  snprintf(link, sizeof link, "/proc/self/fd/%d", fd);
  ssize_t read = readlink(link, path, PATH_MAX);
  if (read < 0) return 0;
  path[read] = 0;
#endif
  if (!ends_in(path, "-wal") && !ends_in(path, "-shm") && !ends_in(path, ".db")) return 0;

  strcat(path, ending);
  return stat(path, found) == 0;
}

// Brings to the disk what was written since the last sync, or forgets it.
static void end_dirty(int fd, int is_forgotten) {
  Path disk, dirty;
  struct stat found;
  if (!stands_beside(fd, ".disk", disk, &found) || !stands_beside(fd, ".dirty", dirty, &found)) return;

  FILE *writes = fopen(dirty, "r"), *reached = fopen(disk, "r+");
  struct dirty write;
  while (!is_forgotten && fread(&write, sizeof write, 1, writes) == 1) {
    char *bytes = malloc(write.size);
    ssize_t read = pread(fd, bytes, write.size, write.at);
    fseeko(reached, write.at, SEEK_SET);
    if (read > 0) fwrite(bytes, 1, (size_t)read, reached);
    free(bytes);
  }
  fclose(writes);
  fclose(reached);
  truncate(dirty, 0);
}

static int sync_fails(int fd) {
  Path path;
  struct stat found;
  if (stands_beside(fd, ".no-return", path, &found)) {
    kill(getpid(), SIGKILL);
    for (;;) pause();
  }

  int once = stands_beside(fd, ".no-next-sync", path, &found);
  if (once) unlink(path);
  int fails = once || stands_beside(fd, ".no-sync", path, &found);
  end_dirty(fd, fails);

  if (fails) errno = EIO;
  return fails;
}

// How many of the bytes fit where they are to be written, or -1 where none does.
static ssize_t fitting(int fd, size_t size, off_t at) {
  Path path;
  struct stat found;
  if (stands_beside(fd, ".writes", path, &found)) {
    if (found.st_size == 0) {
      errno = EIO;
      return -1;
    }
    truncate(path, found.st_size - 1);
  }

  if (!stands_beside(fd, ".room", path, &found) || at + (off_t)size <= found.st_size) return (ssize_t)size;
  if (at < found.st_size) return (ssize_t)(found.st_size - at);

  errno = ENOSPC;
  return -1;
}

// What was written, and is not on the disk before the next sync.
static ssize_t written(int fd, ssize_t size, off_t at) {
  Path path;
  struct stat found;
  if (size <= 0 || !stands_beside(fd, ".dirty", path, &found)) return size;

  struct dirty write = {at, (size_t)size};
  FILE *writes = fopen(path, "a");
  fwrite(&write, sizeof write, 1, writes);
  fclose(writes);
  return size;
}

int OURS(fsync)(int fd) { return sync_fails(fd) ? -1 : (int)SYSTEMS(fsync, fd); }
STANDS_BEFORE(fsync)

ssize_t OURS(write)(int fd, const void *bytes, size_t size) {
  off_t at = lseek(fd, 0, SEEK_CUR);
  ssize_t fits = fitting(fd, size, at);
  return fits < 0 ? fits : written(fd, SYSTEMS(write, fd, bytes, (size_t)fits), at);
}
STANDS_BEFORE(write)

#ifdef __APPLE__
ssize_t ours_pwrite(int fd, const void *bytes, size_t size, off_t at) {
  ssize_t fits = fitting(fd, size, at);
  return fits < 0 ? fits : written(fd, pwrite(fd, bytes, (size_t)fits, at), at);
}
STANDS_BEFORE(pwrite)

// Rust syncs a file by this call here, and SQLite by the one above.
int ours_fcntl(int fd, int command, ...) {
  va_list given;
  va_start(given, command);
  void *argument = va_arg(given, void *);
  va_end(given);
  return command == F_FULLFSYNC && sync_fails(fd) ? -1 : fcntl(fd, command, argument);
}
STANDS_BEFORE(fcntl)
#else
int fdatasync(int fd) { return sync_fails(fd) ? -1 : (int)SYSTEMS(fdatasync, fd); }

ssize_t pwrite64(int fd, const void *bytes, size_t size, off64_t at) {
  ssize_t fits = fitting(fd, size, at);
  return fits < 0 ? fits : written(fd, SYSTEMS(pwrite64, fd, bytes, (size_t)fits, at), at);
}
#endif
