import pathlib

root = pathlib.Path(r"X:\SteamLibrary\steamapps\common\SpiritVale\SpiritVale_Data")
names = [
    "Ancient Ruins",
    "Bunny Woods",
    "Castle Crypt",
    "Castle Dungeon",
    "Castle Keep",
    "Castle Library",
    "Cyber City",
    "Dark Forest",
    "Dark Fortress 1",
    "Dark Fortress 2",
    "Demon's Maw",
    "Desert Field 1",
    "Desert Field 2",
    "Desert Field 3",
    "Dungeon Boss",
    "Dungeon Outside",
    "Enchanted Forest",
    "Eternal Tower",
    "Eternal Tower Boss",
    "Eternal Tower Entrance",
    "Festering Woods 1",
    "Festering Woods 2",
    "Forest Field 1",
    "Forest Field 2",
    "Forge",
    "Goblin Cave 1",
    "Goblin Cave 2",
    "Goblin Field 1",
    "Goblin Village",
    "Goblin Warcamp",
    "Ice Cave",
    "Ice Field",
    "Island Dungeon",
    "Labyrinth 1",
    "Labyrinth 2",
    "Labyrinth 3",
    "Labyrinth 4",
    "Lake Field 1",
    "Mystic Lake 1",
    "Mystic Lake 2",
    "Nevaris",
    "Night Garden",
    "Poison Cave",
    "Port Town",
    "Pvp Arena",
    "Pvp Skirmish",
    "Sanctum Inner",
    "Sanctum Throne",
    "Sewers",
    "Sunken Depths 1",
    "Sunken Depths 2",
    "Sunny Meadows 1",
    "Sunny Meadows 2",
    "Swamp",
    "Swamp Wilderness",
    "Treant Trail",
    "Worm Nest",
    # older labels that may still appear in asset blobs
    "Abyss Castle Crypt",
    "Abyss Castle Dungeon",
    "Abyss Castle Keep",
    "Abyss Castle Library",
    "Windy Desert",
    "Windy Desert North",
    "Windy Desert South",
    "Fairy Glen",
    "The Echoing Spire",
    "The Forge",
    "Crystal Cave",
    "Starfall Tundra",
    "Stormreef Isle",
    "Turtle Nexus",
    "Forest Labyrinth",
    "Lake Field",
    "Wayfarer's Landing",
    "Sanctum of Light",
    "Nevaris Sewers",
    "Sunken Depths",
    "Goblin Field",
    "Forgotten Depths 1",
    "Forgotten Depths 2",
    "Underground Cavern",
]

files = [
    root / "globalgamemanagers.assets",
    root / "resources.assets",
    root / "sharedassets0.assets",
    root / "level0",
]

for f in files:
    if not f.exists():
        continue
    data = f.read_bytes()
    print(f"=== {f.name} size={len(data)} ===")
    hits = []
    for n in names:
        b = n.encode("utf-8")
        start = 0
        while True:
            i = data.find(b, start)
            if i < 0:
                break
            # require plausible length-prefix or null boundaries
            hits.append((i, n))
            start = i + 1
    hits.sort()
    best = []
    i = 0
    while i < len(hits):
        j = i
        while j + 1 < len(hits) and hits[j + 1][0] - hits[i][0] < 12000:
            j += 1
        cluster = hits[i : j + 1]
        seen = set()
        ordered = []
        for _, n in cluster:
            if n not in seen:
                seen.add(n)
                ordered.append(n)
        if len(ordered) >= 25:
            print(
                f"cluster @{hits[i][0]} unique={len(ordered)} span={hits[j][0] - hits[i][0]}"
            )
            print(" | ".join(ordered))
            if len(ordered) > len(best):
                best = ordered
        i = j + 1
    if best:
        print("BEST ORDER:")
        for idx, n in enumerate(best):
            print(f"{idx}: {n}")
