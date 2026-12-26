/*
 * Copyright 2026, RenkuOS Contributors.
 * SPDX-License-Identifier: MIT
 *
 * Native Haiku / RenkuOS desktop integration bridges for RenkuSpotLight:
 * 1. Running GUI application enumeration and activation via BRoster
 * 2. Reveal-and-Select in Tracker via BMessenger("application/x-vnd.Be-TRAK")
 */

#include <Entry.h>
#include <List.h>
#include <Message.h>
#include <Messenger.h>
#include <OS.h>
#include <Path.h>
#include <Roster.h>
#include <SupportDefs.h>

#include <cstdint>
#include <cstring>

namespace {

static const uint32 kTrackerSelectMsg = 'Tsel';
static const char* kTrackerSignature = "application/x-vnd.Be-TRAK";

} // namespace

extern "C" {

typedef void (*RenkuAppPathCallback)(const char* path, void* user_data);

int32_t
renku_roster_list_running_apps(RenkuAppPathCallback cb, void* user_data)
{
	if (cb == nullptr || be_roster == nullptr)
		return -1;

	BList teamList;
	be_roster->GetAppList(&teamList);

	int32_t emitted = 0;
	for (int32 i = 0; i < teamList.CountItems(); ++i) {
		team_id team = static_cast<team_id>(
			reinterpret_cast<intptr_t>(teamList.ItemAt(i)));
		app_info info;
		if (be_roster->GetRunningAppInfo(team, &info) != B_OK)
			continue;
		if ((info.flags & B_BACKGROUND_APP) != 0)
			continue;
		if (std::strcmp(info.signature, "application/x-vnd.RenkuOS-Spotlight") == 0)
			continue;

		BEntry entry(&info.ref, true);
		BPath path;
		if (entry.InitCheck() == B_OK && entry.GetPath(&path) == B_OK
			&& path.Path() != nullptr) {
			cb(path.Path(), user_data);
			++emitted;
		}
	}
	return emitted;
}

int32_t
renku_roster_activate_app_by_path(const char* app_path)
{
	if (app_path == nullptr || app_path[0] == '\0' || be_roster == nullptr)
		return -1;

	entry_ref targetRef;
	if (get_ref_for_path(app_path, &targetRef) != B_OK)
		return -2;

	BList teamList;
	be_roster->GetAppList(&teamList);
	for (int32 i = 0; i < teamList.CountItems(); ++i) {
		team_id team = static_cast<team_id>(
			reinterpret_cast<intptr_t>(teamList.ItemAt(i)));
		app_info info;
		if (be_roster->GetRunningAppInfo(team, &info) != B_OK)
			continue;
		if ((info.flags & B_BACKGROUND_APP) != 0)
			continue;

		bool matched = (info.ref == targetRef);
		if (!matched) {
			BEntry entry(&info.ref, true);
			BPath runningPath;
			if (entry.InitCheck() == B_OK && entry.GetPath(&runningPath) == B_OK
				&& runningPath.Path() != nullptr
				&& std::strcmp(runningPath.Path(), app_path) == 0) {
				matched = true;
			}
		}
		if (matched) {
			status_t st = be_roster->ActivateApp(info.team);
			return (st == B_OK) ? 0 : -3;
		}
	}
	return 1;
}

int32_t
renku_tracker_reveal_and_select(const char* target_path)
{
	if (target_path == nullptr || target_path[0] == '\0')
		return -1;

	entry_ref targetRef;
	if (get_ref_for_path(target_path, &targetRef) != B_OK)
		return -2;

	BEntry targetEntry(&targetRef, false);
	if (targetEntry.InitCheck() != B_OK || !targetEntry.Exists())
		return -3;

	BEntry parentEntry;
	entry_ref parentRef;
	bool hasParent = (targetEntry.GetParent(&parentEntry) == B_OK
		&& parentEntry.GetRef(&parentRef) == B_OK);

	BMessenger tracker(kTrackerSignature);
	if (!tracker.IsValid())
		return -4;

	BMessage openMsg(B_REFS_RECEIVED);
	openMsg.AddRef("refs", hasParent ? &parentRef : &targetRef);
	BMessage reply;
	status_t st = tracker.SendMessage(&openMsg, &reply, 350000, 350000);
	if (st != B_OK) {
		// Fallback asynchronous post if synchronous reply timed out
		if (tracker.SendMessage(&openMsg) != B_OK)
			return -5;
	}

	if (hasParent) {
		snooze(120000);
		BMessage selectMsg(kTrackerSelectMsg);
		selectMsg.AddRef("refs", &targetRef);
		tracker.SendMessage(&selectMsg);
	}
	return 0;
}

} // extern "C"
