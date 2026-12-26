/*
 * Copyright 2026, RenkuOS Contributors.
 * SPDX-License-Identifier: MIT
 *
 * Native RAII BQuery + BVolumeRoster live BFS search bridge for RenkuSpotLight.
 * Every BQuery lives strictly on the stack and is cleared/destroyed on scope
 * exit, guaranteeing zero leaked kernel query descriptors.
 */

#include <Entry.h>
#include <Node.h>
#include <Path.h>
#include <Query.h>
#include <String.h>
#include <Volume.h>
#include <VolumeRoster.h>

#include <cstdint>
#include <cstring>

extern "C" {

typedef int32_t (*RenkuBfsHitCallback)(const char* path, void* user_data);

int32_t
renku_bfs_query_paths(const char* predicate, uint32_t max_hits,
	RenkuBfsHitCallback cb, void* user_data)
{
	if (predicate == nullptr || predicate[0] == '\0' || max_hits == 0
		|| cb == nullptr) {
		return 0;
	}
	const uint32_t kMaxBfsHits = 4096;
	if (max_hits > kMaxBfsHits)
		max_hits = kMaxBfsHits;

	BVolumeRoster roster;
	BVolume volume;
	uint32_t collected = 0;

	while (collected < max_hits && roster.GetNextVolume(&volume) == B_OK) {
		if (!volume.KnowsQuery() || !volume.IsPersistent())
			continue;

		BQuery query;
		if (query.SetVolume(&volume) != B_OK)
			continue;
		if (query.SetPredicate(predicate) != B_OK)
			continue;
		if (query.Fetch() != B_OK)
			continue;

		BEntry entry;
		BPath path;
		while (collected < max_hits && query.GetNextEntry(&entry, false) == B_OK) {
			if (entry.GetPath(&path) != B_OK || path.Path() == nullptr)
				continue;
			int32_t keep_going = cb(path.Path(), user_data);
			collected++;
			if (keep_going == 0) {
				query.Clear();
				return static_cast<int32_t>(collected);
			}
		}
		query.Clear();
	}

	return static_cast<int32_t>(collected);
}

int32_t
renku_bfs_read_attr_string(const char* path, const char* attr_name,
	char* out_buf, uint32_t out_cap)
{
	if (path == nullptr || path[0] == '\0' || attr_name == nullptr
		|| attr_name[0] == '\0' || out_buf == nullptr || out_cap == 0) {
		return -1;
	}
	out_buf[0] = '\0';

	BNode node(path);
	if (node.InitCheck() != B_OK)
		return -2;

	BString value;
	if (node.ReadAttrString(attr_name, &value) != B_OK || value.IsEmpty())
		return -3;

	strlcpy(out_buf, value.String(), out_cap);
	return 0;
}

} // extern "C"
