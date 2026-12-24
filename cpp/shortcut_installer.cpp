/*
 * Copyright 2026, RenkuOS Contributors.
 * SPDX-License-Identifier: MIT
 *
 * Native Haiku/RenkuOS shortcuts_settings BMessage writer for --install-shortcut.
 */

#include <Entry.h>
#include <File.h>
#include <InterfaceDefs.h>
#include <Message.h>
#include <Path.h>
#include <String.h>

#include <cstdint>
#include <cstring>

extern "C" int32_t
renku_install_global_shortcut(const char* settings_path, const char* command,
	uint32_t key_code, uint32_t required_mods, uint32_t forbidden_mods)
{
	if (settings_path == nullptr || command == nullptr || command[0] == '\0')
		return -1;

	BMessage existing;
	{
		BFile readFile(settings_path, B_READ_ONLY);
		if (readFile.InitCheck() == B_OK)
			existing.Unflatten(&readFile);
	}

	// Copy all existing specs except any previous RenkuSpotLight / renku-spotlight entry
	BMessage updated;
	int32 idx = 0;
	BMessage spec;
	while (existing.FindMessage("spec", idx++, &spec) == B_OK) {
		const char* cmd = nullptr;
		if (spec.FindString("command", &cmd) == B_OK && cmd != nullptr) {
			if (std::strstr(cmd, "RenkuSpotLight") != nullptr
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

	BFile writeFile(settings_path, B_WRITE_ONLY | B_CREATE_FILE | B_ERASE_FILE);
	if (writeFile.InitCheck() != B_OK)
		return -2;
	if (updated.Flatten(&writeFile) != B_OK)
		return -3;
	return 0;
}
