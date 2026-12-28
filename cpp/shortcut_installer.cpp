/*
 * Copyright 2026, RenkuOS Contributors.
 * SPDX-License-Identifier: MIT
 *
 * Native Haiku/RenkuOS shortcuts_settings BMessage writer for --install-shortcut.
 */

#include <DataIO.h>
#include <Entry.h>
#include <InterfaceDefs.h>
#include <Message.h>
#include <Path.h>
#include <String.h>

#include <atomic>
#include <cerrno>
#include <cstdint>
#include <cstdio>
#include <cstring>
#include <fcntl.h>
#include <memory>
#include <new>
#include <string>
#include <sys/stat.h>
#include <unistd.h>

namespace {

static constexpr off_t kMaxShortcutsSettingsBytes = 4LL * 1024LL * 1024LL;
static std::atomic<uint64_t> sTmpSeq{0};

static bool
read_existing_message_nofollow(const char* path, BMessage& outMsg)
{
	int fd = ::open(path, O_RDONLY | O_NOFOLLOW | O_NONBLOCK | O_CLOEXEC);
	if (fd < 0)
		return false;
	struct stat st = {};
	if (::fstat(fd, &st) != 0 || !S_ISREG(st.st_mode)
		|| st.st_size <= 0 || st.st_size > kMaxShortcutsSettingsBytes) {
		::close(fd);
		return false;
	}
	size_t fileSize = static_cast<size_t>(st.st_size);
	std::unique_ptr<uint8_t[]> buf(new (std::nothrow) uint8_t[fileSize]);
	if (!buf) {
		::close(fd);
		return false;
	}
	size_t totalRead = 0;
	while (totalRead < fileSize) {
		ssize_t n = ::read(fd, buf.get() + totalRead, fileSize - totalRead);
		if (n < 0) {
			if (errno == EINTR)
				continue;
			::close(fd);
			return false;
		}
		if (n == 0)
			break;
		totalRead += static_cast<size_t>(n);
	}
	::close(fd);
	if (totalRead == 0)
		return false;
	BMemoryIO mem(buf.get(), totalRead);
	return outMsg.Unflatten(&mem) == B_OK;
}

static bool
write_message_atomic_nofollow(const char* settingsPath, const BMessage& msg)
{
	// Refuse overwriting a symlink target (SL-M3).
	struct stat targetSt = {};
	if (::lstat(settingsPath, &targetSt) == 0 && S_ISLNK(targetSt.st_mode))
		return false;

	BMallocIO flat;
	if (msg.Flatten(&flat) != B_OK)
		return false;

	const uint8_t* data = static_cast<const uint8_t*>(flat.Buffer());
	size_t len = flat.BufferLength();
	if (data == nullptr || len == 0 || len > static_cast<size_t>(kMaxShortcutsSettingsBytes))
		return false;

	int fd = -1;
	std::string tmpPath;
	for (int attempt = 0; attempt < 32; ++attempt) {
		uint64_t seq = sTmpSeq.fetch_add(1, std::memory_order_relaxed);
		char suffix[64];
		std::snprintf(suffix, sizeof(suffix), ".tmp.%lld.%llu",
			static_cast<long long>(::getpid()),
			static_cast<unsigned long long>(seq));
		tmpPath = std::string(settingsPath) + suffix;
		fd = ::open(tmpPath.c_str(),
			O_WRONLY | O_CREAT | O_EXCL | O_NOFOLLOW | O_CLOEXEC, 0600);
		if (fd >= 0)
			break;
		if (errno != EEXIST)
			return false;
	}
	if (fd < 0)
		return false;

	size_t written = 0;
	while (written < len) {
		ssize_t n = ::write(fd, data + written, len - written);
		if (n < 0) {
			if (errno == EINTR)
				continue;
			::close(fd);
			::unlink(tmpPath.c_str());
			return false;
		}
		written += static_cast<size_t>(n);
	}
	if (::fsync(fd) != 0) {
		::close(fd);
		::unlink(tmpPath.c_str());
		return false;
	}
	if (::close(fd) != 0) {
		::unlink(tmpPath.c_str());
		return false;
	}
	// Re-verify target is not a symlink right before atomic rename.
	if (::lstat(settingsPath, &targetSt) == 0 && S_ISLNK(targetSt.st_mode)) {
		::unlink(tmpPath.c_str());
		return false;
	}
	if (::rename(tmpPath.c_str(), settingsPath) != 0) {
		::unlink(tmpPath.c_str());
		return false;
	}
	return true;
}

} // namespace

extern "C" int32_t
renku_install_global_shortcut(const char* settings_path, const char* command,
	uint32_t key_code, uint32_t required_mods, uint32_t forbidden_mods)
{
	if (settings_path == nullptr || command == nullptr || command[0] == '\0')
		return -1;

	BMessage existing;
	read_existing_message_nofollow(settings_path, existing);

	// Copy all existing specs except any previous RenkuSpotLight / renku-spotlight entry
	BMessage updated;
	int32 idx = 0;
	BMessage spec;
	while (existing.FindMessage("spec", idx++, &spec) == B_OK) {
		const char* cmd = nullptr;
		if (spec.FindString("command", &cmd) == B_OK && cmd != nullptr) {
			if (std::strstr(cmd, "RenkuSpotLight") != nullptr
				|| std::strstr(cmd, "/apps/Spotlight") != nullptr
				|| std::strstr(cmd, "renku-spotlight") != nullptr) {
				continue;
			}
		}
		updated.AddMessage("spec", &spec);
	}

	// Build a native ShortcutsSpec BMessage compatible with shortcut_catcher & Shortcuts preflet
	BMessage newSpec;
	newSpec.AddString("class", "ShortcutsSpec");
	newSpec.AddString("command", command);
	newSpec.AddInt32("key", static_cast<int32>(key_code));

	// 4 modifier columns: Shift, Control, Command (Alt/Cmd), Option
	newSpec.AddInt32("mcidx", (required_mods & B_SHIFT_KEY) ? 1 : 0);
	newSpec.AddInt32("mcidx", (required_mods & B_CONTROL_KEY) ? 1 : 0);
	newSpec.AddInt32("mcidx", (required_mods & B_COMMAND_KEY) ? 1 : 0);
	newSpec.AddInt32("mcidx", (required_mods & B_OPTION_KEY) ? 1 : 0);

	BMessage tester;
	tester.AddString("class", "HasBitsFieldTester");
	tester.AddInt32("rqBits", static_cast<int32>(required_mods));
	tester.AddInt32("fbBits", static_cast<int32>(forbidden_mods));
	newSpec.AddMessage("modtester", &tester);

	BMessage actuator;
	actuator.AddString("class", "LaunchCommandActuator");
	actuator.AddString("largv", command);
	newSpec.AddMessage("act", &actuator);

	updated.AddMessage("spec", &newSpec);

	if (!write_message_atomic_nofollow(settings_path, updated))
		return -2;
	return 0;
}
