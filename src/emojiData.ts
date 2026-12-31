// Full base Unicode emoji catalog across all 9 standard categories, with searchable names,
// shortcode lookup, and persisted recently-used history.

export interface EmojiItem {
  e: string;       // Unicode emoji glyph
  n: string;       // primary display/shortcode name (e.g. "grinning_face")
  k: string;       // lowercase searchable keywords
}

export interface EmojiCategory {
  id: string;
  label: string;
  icon: string;
  items: EmojiItem[];
}

/** Parse compact `"emoji:name keywords|..."` strings into structured EmojiItem arrays. */
function parse(raw: string): EmojiItem[] {
  const out: EmojiItem[] = [];
  const seen = new Set<string>();
  for (const part of raw.split("|")) {
    const t = part.trim();
    if (!t) continue;
    const colon = t.indexOf(":");
    const e = colon >= 0 ? t.slice(0, colon).trim() : t;
    const rest = colon >= 0 ? t.slice(colon + 1).trim() : "";
    if (!e || seen.has(e)) continue;
    seen.add(e);
    const words = rest.split(/\s+/).filter(Boolean);
    const n = words[0] ?? "";
    const k = rest.toLowerCase().replace(/_/g, " ");
    out.push({ e, n, k: `${n} ${k}`.trim() });
  }
  return out;
}

const SMILEYS = parse([
  "😀:grinning face smile happy", "😃:smiley grinning big eyes happy", "😄:smile grinning eyes laugh",
  "😁:grin beaming eyes", "😆:laughing squinting xd haha", "😅:sweat_smile nervous laugh relief",
  "🤣:rofl rolling laughing lol lmao", "😂:joy tears laughing lol lmao", "🙂:slightly_smiling_face smile",
  "🙃:upside_down_face sarcasm silly", "🫠:melting_face melt hot embarrassed", "😉:wink flirt",
  "😊:blush smiling eyes warm", "😇:innocent halo angel", "🥰:smiling_face_with_hearts love adore",
  "😍:heart_eyes love crush", "🤩:star_struck amazed wow", "😘:kissing_heart kiss love",
  "😗:kissing kiss", "☺️:relaxed blushing", "😚:kissing_closed_eyes kiss", "😙:kissing_smiling_eyes kiss",
  "🥲:smiling_face_with_tear proud sad happy", "😋:yum delicious tasty tongue", "😛:stuck_out_tongue playful",
  "😜:stuck_out_tongue_winking_eye crazy playful", "🤪:zany_face goofy silly wild",
  "😝:stuck_out_tongue_closed_eyes playful", "🤑:money_mouth_face rich cash",
  "🤗:hugs hugging warm", "🤭:hand_over_mouth oops giggle", "🫢:face_with_open_eyes_and_hand_over_mouth gasp shock",
  "🫣:face_with_peeking_eye peek shy scared", "🤫:shushing_face shh quiet secret",
  "🤔:thinking hmm wonder", "🫡:saluting_face salute respect yes sir", "🤐:zipper_mouth_face quiet zip secret",
  "🤨:raised_eyebrow sus skeptical", "😐:neutral_face meh blank", "😑:expressionless blank deadpan",
  "😶:no_mouth silent speechless", "🫥:dotted_line_face invisible disappear", "😶‍🌫️:face_in_clouds fog dazed",
  "😏:smirk smug sly", "😒:unamused annoyed side eye", "🙄:roll_eyes eye roll whatever",
  "😬:grimacing awkward eek", "😮‍💨:face_exhaling sigh relief", "🤥:lying_face pinocchio lie",
  "🫨:shaking_face shock vibrate", "🙂‍↔️:head_shaking_horizontally no shake", "🙂‍↕️:head_shaking_vertically yes nod",
  "😌:relieved calm peace", "😔:pensive sad down", "😪:sleepy tired", "🤤:drooling_face drool",
  "😴:sleeping zzz sleep tired", "😷:mask sick medical", "🤒:face_with_thermometer sick fever",
  "🤕:face_with_head_bandage hurt injured", "🤢:nauseated_face sick gross", "🤮:vomiting_face puke throw up",
  "🤧:sneezing_face achoo cold", "🥵:hot_face heat sweat", "🥶:cold_face freezing ice",
  "🥴:woozy_face dizzy drunk", "😵:dizzy_face knocked out", "😵‍💫:face_with_spiral_eyes confused hypnotized",
  "🤯:exploding_head mind blown", "🤠:cowboy_hat_face yeehaw", "🥳:partying_face party celebrate birthday",
  "🥸:disguised_face incognito spy", "😎:sunglasses cool shades", "🤓:nerd_face geek glasses",
  "🧐:monocle_face inspect classy", "😕:confused unsure", "🫤:face_with_diagonal_mouth meh skeptical",
  "😟:worried anxious", "🙁:slightly_frowning_face sad", "☹️:frowning_face sad",
  "😮:open_mouth pog surprised wow", "😯:hushed surprised", "😲:astonished shocked",
  "😳:flushed blushing embarrassed", "🥺:pleading_face puppy eyes please", "🥹:face_holding_back_tears emotional proud",
  "😦:frowning_open_mouth shock", "😧:anguished pain", "😨:fearful scared", "😰:cold_sweat anxious nervous",
  "😥:disappointed_relieved sad sweat", "😢:cry tear sad", "😭:sob crying loudly bawling",
  "😱:scream terrified omg", "😖:confounded frustrated", "😣:persevere struggle",
  "😞:disappointed sad", "😓:sweat downcast", "😩:weary tired", "😫:tired_face exhausted",
  "🥱:yawning_face yawn bored", "😤:triumph steam proud mad", "😡:rage angry red mad",
  "😠:angry mad upset", "🤬:cursing_face swear angry symbols", "😈:smiling_imp devil evil purple",
  "👿:imp angry devil", "💀:skull dead bruh lmao", "☠️:skull_and_crossbones pirate poison dead",
  "💩:poop hankey crap", "🤡:clown_face clown", "👹:japanese_ogre monster oni",
  "👺:japanese_goblin tengu", "👻:ghost spooky boo", "👽:alien ufo space", "👾:space_invader game arcade",
  "🤖:robot bot ai", "😺:smiley_cat cat", "😸:smile_cat cat", "😹:joy_cat cat", "😻:heart_eyes_cat cat",
  "😼:smirk_cat cat", "😽:kissing_cat cat", "🙀:scream_cat cat", "😿:crying_cat_face cat",
  "😾:pouting_cat cat", "🙈:see_no_evil monkey", "🙉:hear_no_evil monkey", "🙊:speak_no_evil monkey",
  "💋:kiss_mark lips", "💌:love_letter mail", "💘:cupid heart arrow", "💝:gift_heart ribbon",
  "💖:sparkling_heart", "💗:heartpulse growing", "💓:heartbeat", "💞:revolving_hearts",
  "💕:two_hearts", "💟:heart_decoration", "❣️:heavy_heart_exclamation", "💔:broken_heart",
  "❤️‍🔥:heart_on_fire passion", "❤️‍🩹:mending_heart heal", "❤️:heart red love", "🩷:pink_heart love",
  "🧡:orange_heart", "💛:yellow_heart", "💚:green_heart", "💙:blue_heart", "🩵:light_blue_heart",
  "💜:purple_heart", "🤎:brown_heart", "🖤:black_heart", "🩶:grey_heart", "🤍:white_heart",
  "💯:100 hundred perfect", "💢:anger comic mad", "💥:boom collision explosion", "💫:dizzy star",
  "💦:sweat_drops water splash", "💨:dash wind fast", "🕳️:hole", "💬:speech_balloon chat",
  "👁️‍🗨️:eye_speech_bubble", "🗨️:left_speech_bubble", "🗯️:right_anger_bubble", "💭:thought_balloon think",
  "💤:zzz sleep",
].join("|"));

const PEOPLE = parse([
  "👋:wave hello bye", "🤚:raised_back_of_hand stop", "🖐️:hand_splayed five", "✋:raised_hand stop high five",
  "🖖:vulcan_salute spock", "🫱:rightwards_hand", "🫲:leftwards_hand", "🫳:palm_down_hand",
  "🫴:palm_up_hand", "🫷:leftwards_pushing_hand", "🫸:rightwards_pushing_hand",
  "👌:ok_hand ok nice", "🤌:pinched_fingers italian chef kiss", "🤏:pinching_hand tiny small",
  "✌️:v peace victory", "🤞:crossed_fingers luck hope", "🫰:hand_with_index_finger_and_thumb_crossed snap money love",
  "🤟:love_you_gesture rock", "🤘:metal rock on", "🤙:call_me_hand shaka",
  "👈:point_left left", "👉:point_right right", "👆:point_up_2 up", "🖕:middle_finger fu",
  "👇:point_down down", "☝️:point_up one", "🫵:index_pointing_at_the_viewer you point",
  "👍:thumbsup +1 like yes", "👎:thumbsdown -1 dislike no", "✊:fist raised power",
  "👊:punch fist bump", "🤛:fist_left bump", "🤜:fist_right bump", "👏:clap applause bravo",
  "🙌:raised_hands hooray praise", "🫶:heart_hands love", "👐:open_hands", "🤲:palms_up_together",
  "🤝:handshake deal agree", "🙏:pray please thanks hope", "✍️:writing_hand write",
  "💅:nail_care sassy slay", "🤳:selfie phone", "💪:muscle strong flex gym", "🦾:mechanical_arm cyborg",
  "🦿:mechanical_leg", "🦵:leg", "🦶:foot", "👂:ear listen", "🦻:ear_with_hearing_aid",
  "👃:nose smell", "🧠:brain smart genius", "🫀:anatomical_heart", "🫁:lungs", "🦷:tooth",
  "🦴:bone", "👀:eyes look see", "👁️:eye", "👅:tongue", "👄:lips mouth", "🫦:biting_lip nervous flirt",
  "👶:baby", "🧒:child", "👦:boy", "👧:girl", "🧑:person", "👱:blond_haired_person", "👨:man",
  "🧔:bearded_person beard", "👩:woman", "🧓:older_person", "👴:older_man", "👵:older_woman",
  "🙍:frowning_person", "🙎:pouting_person", "🙅:no_good x", "🙆:ok_person", "💁:tipping_hand_person sassy",
  "🙋:raising_hand me", "🧏:deaf_person", "🙇:bow sorry respect", "🤦:facepalm smh", "🤷:shrug idk",
  "👮:police_officer cop", "🕵️:detective spy", "💂:guard", "🥷:ninja stealth", "👷:construction_worker",
  "🫅:person_with_crown royalty", "🤴:prince", "👸:princess", "👳:person_with_turban",
  "👲:man_with_gua_pi_mao", "🧕:woman_with_headscarf", "🤵:person_in_tuxedo", "👰:person_with_veil",
  "🤰:pregnant_woman", "🫃:pregnant_man", "🫄:pregnant_person", "🤱:breast_feeding",
  "👼:angel cherub", "🎅:santa christmas", "🤶:mrs_claus", "🦸:superhero", "🦹:supervillain",
  "🧙:mage wizard", "🧚:fairy", "🧛:vampire", "🧜:merperson", "🧝:elf", "🧞:genie", "🧟:zombie",
  "🧌:troll", "💆:massage", "💇:haircut", "🚶:walking", "🧍:standing_person", "🧎:kneeling_person",
  "🏃:runner running", "💃:dancer dance", "🕺:man_dancing dance", "🕴️:business_suit_levitating",
  "👯:dancers party", "🧖:sauna_person", "🧗:climbing", "🤺:person_fencing", "🏇:horse_racing",
  "⛷️:skier", "🏂:snowboarder", "🏌️:golfing", "🏄:surfer", "🚣:rowboat", "🏊:swimmer",
  "⛹️:bouncing_ball_person", "🏋️:weight_lifting gym", "🚴:bicyclist", "🚵:mountain_bicyclist",
  "🤸:cartwheeling", "🤼:wrestling", "🤽:water_polo", "🤾:handball", "🤹:juggling",
  "🧘:lotus_position yoga meditate", "🛀:bath", "🛌:sleeping_bed", "🫂:people_hugging hug",
  "🗣️:speaking_head talk", "👤:bust_in_silhouette user", "👥:busts_in_silhouette users",
  "👣:footprints", "👪:family", "👫:couple", "👬:two_men_holding_hands", "👭:two_women_holding_hands",
  "💏:couplekiss", "💑:couple_with_heart",
].join("|"));

const NATURE = parse([
  "🐵:monkey_face", "🐒:monkey", "🦍:gorilla", "🦧:orangutan", "🐶:dog puppy", "🐕:dog2",
  "🦮:guide_dog", "🐕‍🦺:service_dog", "🐩:poodle", "🐺:wolf", "🦊:fox_face fox", "🦝:raccoon",
  "🐱:cat kitty", "🐈:cat2", "🐈‍⬛:black_cat", "🦁:lion", "🐯:tiger", "🐅:tiger2", "🐆:leopard",
  "🐴:horse", "🫎:moose", "🫏:donkey", "🐎:racehorse", "🦄:unicorn", "🦓:zebra", "🦌:deer",
  "🦬:bison", "🐮:cow", "🐂:ox", "🐃:water_buffalo", "🐄:cow2", "🐷:pig", "🐖:pig2", "🐗:boar",
  "🐽:pig_nose", "🐏:ram", "🐑:sheep", "🐐:goat greatest", "🐪:dromedary_camel", "🐫:camel",
  "🦙:llama", "🦒:giraffe", "🐘:elephant", "🦣:mammoth", "🦏:rhinoceros", "🦛:hippopotamus",
  "🐭:mouse", "🐁:mouse2", "🐀:rat", "🐹:hamster", "🐰:rabbit bunny", "🐇:rabbit2", "🐿️:chipmunk",
  "🦫:beaver", "🦔:hedgehog", "🦇:bat", "🐻:bear", "🐻‍❄️:polar_bear", "🐨:koala", "🐼:panda_face panda",
  "🦥:sloth", "🦦:otter", "🦨:skunk", "🦘:kangaroo", "🦡:badger", "🐾:feet paws", "🦃:turkey",
  "🐔:chicken", "🐓:rooster", "🐣:hatching_chick", "🐤:baby_chick", "🐥:hatched_chick", "🐦:bird",
  "🐧:penguin", "🕊️:dove peace", "🦅:eagle", "🦆:duck", "🦢:swan", "🦉:owl", "🦤:dodo",
  "🪶:feather", "🦩:flamingo", "🦚:peacock", "🦜:parrot", "🪽:wing", "🐦‍⬛:black_bird", "🪿:goose",
  "🐦‍🔥:phoenix firebird", "🐸:frog pepe", "🐊:crocodile", "🐢:turtle", "🦎:lizard", "🐍:snake",
  "🐲:dragon_face", "🐉:dragon", "🦕:sauropod dino", "🦖:t_rex dinosaur", "🐳:whale", "🐋:whale2",
  "🐬:dolphin", "🦭:seal", "🐟:fish", "🐠:tropical_fish", "🐡:blowfish", "🦈:shark", "🐙:octopus",
  "🐚:shell", "🪸:coral", "🪼:jellyfish", "🐌:snail slow", "🦋:butterfly", "🐛:bug", "🐜:ant",
  "🐝:bee honeybee", "🪲:beetle", "🐞:lady_beetle", "🦗:cricket", "🪳:cockroach", "🕷️:spider",
  "🕸️:spider_web", "🦂:scorpion", "🦟:mosquito", "🪰:fly", "🪱:worm", "🦠:microbe germ",
  "💐:bouquet flowers", "🌸:cherry_blossom sakura", "💮:white_flower", "🪷:lotus", "🏵️:rosette",
  "🌹:rose", "🥀:wilted_flower dead rose", "🌺:hibiscus", "🌻:sunflower", "🌼:blossom", "🌷:tulip",
  "🪻:hyacinth", "🌱:seedling sprout", "🪴:potted_plant", "🌲:evergreen_tree pine", "🌳:deciduous_tree",
  "🌴:palm_tree", "🌵:cactus", "🌾:ear_of_rice", "🌿:herb", "☘️:shamrock", "🍀:four_leaf_clover luck",
  "🍁:maple_leaf", "🍂:fallen_leaf autumn", "🍃:leaves wind", "🪹:empty_nest", "🪺:nest_with_eggs",
  "🍄:mushroom", "🍄‍🟫:brown_mushroom", "🌍:earth_africa world", "🌎:earth_americas world",
  "🌏:earth_asia world", "🌐:globe_with_meridians web", "🪨:rock", "🌑:new_moon", "🌒:waxing_crescent_moon",
  "🌓:first_quarter_moon", "🌔:moon", "🌕:full_moon", "🌖:waning_gibbous_moon", "🌗:last_quarter_moon",
  "🌘:waning_crescent_moon", "🌙:crescent_moon night", "🌚:new_moon_with_face", "🌛:first_quarter_moon_with_face",
  "🌜:last_quarter_moon_with_face", "☀️:sunny sun", "🌝:full_moon_with_face", "🌞:sun_with_face",
  "🪐:ringed_planet saturn", "⭐:star", "🌟:star2 glowing", "🌠:stars shooting", "🌌:milky_way galaxy",
  "☁️:cloud", "⛅:partly_sunny", "⛈️:thunder_cloud_and_rain", "🌤️:sun_behind_small_cloud",
  "🌥️:sun_behind_large_cloud", "🌦️:sun_behind_rain_cloud", "🌧️:cloud_with_rain", "🌨️:cloud_with_snow",
  "🌩️:cloud_with_lightning", "🌪️:tornado", "🌫️:fog", "🌬️:wind_face", "🌀:cyclone", "🌈:rainbow",
  "🌂:closed_umbrella", "☂️:umbrella", "☔:umbrella_with_rain_drops", "⛱️:parasol_on_ground",
  "⚡:zap lightning electric", "❄️:snowflake cold", "☃️:snowman_with_snow", "⛄:snowman",
  "☄️:comet", "🔥:fire lit flame hot", "💧:droplet water", "🌊:ocean wave",
].join("|"));

const FOOD = parse([
  "🍇:grapes", "🍈:melon", "🍉:watermelon", "🍊:tangerine orange", "🍋:lemon", "🍋‍🟩:lime",
  "🍌:banana", "🍍:pineapple", "🥭:mango", "🍎:apple red", "🍏:green_apple", "🍐:pear",
  "🍑:peach", "🍒:cherries", "🍓:strawberry", "🫐:blueberries", "🥝:kiwi_fruit", "🍅:tomato",
  "🫒:olive", "🥥:coconut", "🥑:avocado", "🍆:eggplant", "🥔:potato", "🥕:carrot", "🌽:corn",
  "🌶️:hot_pepper spicy", "🫑:bell_pepper", "🥒:cucumber", "🥬:leafy_green", "🥦:broccoli",
  "🧄:garlic", "🧅:onion", "🥜:peanuts", "🫘:beans", "🌰:chestnut", "🫚:ginger_root", "🫛:pea_pod",
  "🍞:bread", "🥐:croissant", "🥖:baguette_bread", "🫓:flatbread", "🥨:pretzel", "🥯:bagel",
  "🥞:pancakes", "🧇:waffle", "🧀:cheese", "🍖:meat_on_bone", "🍗:poultry_leg chicken",
  "🥩:cut_of_meat steak", "🥓:bacon", "🍔:hamburger burger", "🍟:fries", "🍕:pizza", "🌭:hotdog",
  "🥪:sandwich", "🌮:taco", "🌯:burrito", "🫔:tamale", "🥙:stuffed_flatbread kebab", "🧆:falafel",
  "🥚:egg", "🍳:fried_egg cooking", "🥘:shallow_pan_of_food", "🍲:stew", "🫕:fondue",
  "🥣:bowl_with_spoon cereal", "🥗:green_salad", "🍿:popcorn movie", "🧈:butter", "🧂:salt salty",
  "🥫:canned_food", "🍱:bento", "🍘:rice_cracker", "🍙:rice_ball", "🍚:rice", "🍛:curry",
  "🍜:ramen noodles", "🍝:spaghetti pasta", "🍠:sweet_potato", "🍢:oden", "🍣:sushi",
  "🍤:fried_shrimp", "🍥:fish_cake", "🥮:moon_cake", "🍡:dango", "🥟:dumpling", "🥠:fortune_cookie",
  "🥡:takeout_box", "🦀:crab", "🦞:lobster", "🦐:shrimp", "🦑:squid", "🦪:oyster",
  "🍦:icecream soft serve", "🍧:shaved_ice", "🍨:ice_cream", "🍩:doughnut donut", "🍪:cookie",
  "🎂:birthday cake", "🍰:cake shortcake", "🧁:cupcake", "🥧:pie", "🍫:chocolate_bar",
  "🍬:candy", "🍭:lollipop", "🍮:custard", "🍯:honey_pot", "🍼:baby_bottle", "🥛:milk_glass",
  "☕:coffee espresso", "🫖:teapot", "🍵:tea matcha", "🍶:sake", "🍾:champagne", "🍷:wine_glass",
  "🍸:cocktail", "🍹:tropical_drink", "🍺:beer", "🍻:beers cheers", "🥂:clinking_glasses cheers",
  "🥃:tumbler_glass whiskey", "🫗:pouring_liquid", "🥤:cup_with_straw soda", "🧋:bubble_tea boba",
  "🧃:beverage_box juice", "🧉:mate", "🧊:ice_cube", "🥢:chopsticks", "🍽️:plate_with_cutlery",
  "🍴:fork_and_knife", "🥄:spoon", "🔪:hocho knife", "🫙:jar", "🏺:amphora",
].join("|"));

const TRAVEL = parse([
  "🗺️:world_map", "🧭:compass", "🏔️:mountain_snow", "⛰️:mountain", "🌋:volcano", "🗻:mount_fuji",
  "🏕️:camping", "🏖️:beach_umbrella", "🏜️:desert", "🏝️:desert_island", "🏞️:national_park",
  "🏟️:stadium", "🏛️:classical_building", "🏗️:building_construction", "🧱:bricks", "🪵:wood",
  "🛖:hut", "🏘️:houses", "🏚️:derelict_house", "🏠:house home", "🏡:house_with_garden",
  "🏢:office", "🏣:post_office", "🏤:european_post_office", "🏥:hospital", "🏦:bank", "🏨:hotel",
  "🏩:love_hotel", "🏪:convenience_store", "🏫:school", "🏬:department_store", "🏭:factory",
  "🏯:japanese_castle", "🏰:european_castle", "💒:wedding", "🗼:tokyo_tower", "🗽:statue_of_liberty",
  "⛪:church", "🕌:mosque", "🛕:hindu_temple", "🕍:synagogue", "⛩️:shinto_shrine", "🕋:kaaba",
  "⛲:fountain", "⛺:tent", "🌁:foggy", "🌃:night_with_stars", "🏙️:cityscape", "🌄:sunrise_over_mountains",
  "🌅:sunrise", "🌆:city_sunset", "🌇:city_sunrise", "🌉:bridge_at_night", "♨️:hotsprings",
  "🎠:carousel_horse", "🛝:playground_slide", "🎡:ferris_wheel", "🎢:roller_coaster", "💈:barber",
  "🎪:circus_tent", "🚂:steam_locomotive train", "🚃:railway_car", "🚄:bullettrain_side",
  "🚅:bullettrain_front", "🚆:train2", "🚇:metro", "🚈:light_rail", "🚉:station", "🚊:tram",
  "🚝:monorail", "🚞:mountain_railway", "🚋:train", "🚌:bus", "🚍:oncoming_bus", "🚎:trolleybus",
  "🚐:minibus", "🚑:ambulance", "🚒:fire_engine", "🚓:police_car", "🚔:oncoming_police_car",
  "🚕:taxi", "🚖:oncoming_taxi", "🚗:car red automobile", "🚘:oncoming_automobile", "🚙:blue_car suv",
  "🛻:pickup_truck", "🚚:truck", "🚛:articulated_lorry", "🚜:tractor", "🏎️:racing_car f1",
  "🏍️:motorcycle", "🛵:motor_scooter", "🦽:manual_wheelchair", "🦼:motorized_wheelchair",
  "🛺:auto_rickshaw", "🚲:bike bicycle", "🛴:kick_scooter", "🛹:skateboard", "🛼:roller_skate",
  "🚏:busstop", "🛣️:motorway", "🛤️:railway_track", "🛢️:oil_drum", "⛽:fuelpump gas", "🛞:wheel",
  "🚨:rotating_light siren alert", "🚥:traffic_light", "🚦:vertical_traffic_light", "🛑:stop_sign",
  "🚧:construction", "⚓:anchor", "🛟:ring_buoy", "⛵:boat sailboat", "🛶:canoe", "🚤:speedboat",
  "🛳️:passenger_ship", "⛴️:ferry", "🛥️:motor_boat", "🚢:ship", "✈️:airplane plane",
  "🛩️:small_airplane", "🛫:flight_departure", "🛬:flight_arrival", "🪂:parachute", "💺:seat",
  "🚁:helicopter", "🚟:suspension_railway", "🚠:mountain_cableway", "🚡:aerial_tramway",
  "🛰️:artificial_satellite", "🚀:rocket launch moon", "🛸:flying_saucer ufo", "🛎️:bellhop_bell",
  "🧳:luggage", "⌛:hourglass", "⏳:hourglass_flowing_sand", "⌚:watch", "⏰:alarm_clock",
  "⏱️:stopwatch", "⏲️:timer_clock", "🕰️:mantelpiece_clock", "🕛:clock12", "🕐:clock1",
  "🕑:clock2", "🕒:clock3", "🕓:clock4", "🕔:clock5", "🕕:clock6", "🕖:clock7", "🕗:clock8",
  "🕘:clock9", "🕙:clock10", "🕚:clock11", "🌡️:thermometer",
].join("|"));

const ACTIVITIES = parse([
  "🎃:jack_o_lantern halloween", "🎄:christmas_tree", "🎆:fireworks", "🎇:sparkler", "🧨:firecracker",
  "✨:sparkles magic shine", "🎈:balloon party", "🎉:tada party congrats", "🎊:confetti_ball",
  "🎋:tanabata_tree", "🎍:bamboo", "🎎:dolls", "🎏:flags carp", "🎐:wind_chime", "🎑:rice_scene",
  "🧧:red_envelope", "🎀:ribbon", "🎁:gift present", "🎗️:reminder_ribbon", "🎟️:tickets",
  "🎫:ticket", "🎖️:medal_military", "🏆:trophy win champion", "🏅:medal_sports", "🥇:1st_place_medal gold",
  "🥈:2nd_place_medal silver", "🥉:3rd_place_medal bronze", "⚽:soccer football", "⚾:baseball",
  "🥎:softball", "🏀:basketball", "🏐:volleyball", "🏈:football nfl", "🏉:rugby_football",
  "🎾:tennis", "🥏:flying_disc frisbee", "🎳:bowling", "🏏:cricket_game", "🏑:field_hockey",
  "🏒:ice_hockey", "🥍:lacrosse", "🏓:ping_pong", "🏸:badminton", "🥊:boxing_glove",
  "🥋:martial_arts_uniform", "🥅:goal_net", "⛳:golf", "⛸️:ice_skate", "🎣:fishing_pole_and_fish",
  "🤿:diving_mask", "🎽:running_shirt_with_sash", "🎿:ski", "🛷:sled", "🥌:curling_stone",
  "🎯:dart target bullseye", "🪀:yo_yo", "🪁:kite", "🔫:gun water pistol", "🎱:8ball pool",
  "🔮:crystal_ball magic", "🪄:magic_wand", "🎮:video_game gg controller gaming", "🕹️:joystick arcade",
  "🎰:slot_machine casino", "🎲:game_die dice", "🧩:jigsaw puzzle", "🧸:teddy_bear",
  "🪅:pinata", "🪩:mirror_ball disco", "🪆:nesting_dolls", "♠️:spades", "♥️:hearts",
  "♦️:diamonds", "♣️:clubs", "♟️:chess_pawn", "🃏:black_joker", "🀄:mahjong", "🎴:flower_playing_cards",
  "🎭:performing_arts theater drama", "🖼️:framed_picture art", "🎨:art palette paint",
  "🧵:thread", "🪡:sewing_needle", "🧶:yarn", "🪢:knot",
].join("|"));

const OBJECTS = parse([
  "👓:eyeglasses", "🕶️:dark_sunglasses", "🥽:goggles", "🥼:lab_coat", "🦺:safety_vest",
  "👔:necktie", "👕:shirt", "👖:jeans", "🧣:scarf", "🧤:gloves", "🧥:coat", "🧦:socks",
  "👗:dress", "👘:kimono", "🥻:sari", "🩱:one_piece_swimsuit", "🩲:swim_brief", "🩳:shorts",
  "👙:bikini", "👚:womans_clothes", "🪭:folding_hand_fan", "👛:purse", "👜:handbag", "👝:pouch",
  "🛍️:shopping", "🎒:school_satchel backpack", "🩴:thong_sandal", "👞:mans_shoe", "👟:athletic_shoe",
  "🥾:hiking_boot", "🥿:flat_shoe", "👠:high_heel", "👡:sandal", "🩰:ballet_shoes", "👢:boot",
  "🪮:hair_pick", "👑:crown king queen", "👒:womans_hat", "🎩:tophat", "🎓:mortar_board graduation",
  "🧢:billed_cap cap lie", "🪖:military_helmet", "⛑️:rescue_worker_helmet", "📿:prayer_beads",
  "💄:lipstick", "💍:ring", "💎:gem diamond", "🔇:mute speaker", "🔈:speaker", "🔉:sound",
  "🔊:loud_sound", "📢:loudspeaker announce", "📣:mega megaphone", "📯:postal_horn", "🔔:bell notify",
  "🔕:no_bell", "🎼:musical_score", "🎵:musical_note music", "🎶:notes music", "🎙️:studio_microphone",
  "🎚️:level_slider", "🎛️:control_knobs", "🎤:microphone mic karaoke", "🎧:headphones audio",
  "📻:radio", "🎷:saxophone", "🪗:accordion", "🎸:guitar", "🎹:musical_keyboard piano",
  "🎺:trumpet", "🎻:violin", "🪕:banjo", "🥁:drum", "🪘:long_drum", "🪇:maracas", "🪈:flute",
  "📱:iphone phone mobile", "📲:calling", "☎️:telephone", "📞:telephone_receiver", "📟:pager",
  "📠:fax", "🔋:battery", "🪫:low_battery", "🔌:electric_plug", "💻:computer laptop pc",
  "🖥️:desktop_computer monitor pc", "🖨️:printer", "⌨️:keyboard", "🖱️:computer_mouse",
  "🖲️:trackball", "💽:minidisc", "💾:floppy_disk save", "💿:cd", "📀:dvd", "🧮:abacus",
  "🎥:movie_camera", "🎞️:film_strip", "📽️:film_projector", "🎬:clapper movie", "📺:tv",
  "📷:camera photo", "📸:camera_flash", "📹:video_camera", "📼:vhs", "🔍:mag search",
  "🔎:mag_right search", "🕯️:candle", "💡:bulb idea light", "🔦:flashlight", "🏮:izakaya_lantern",
  "🪔:diya_lamp", "📔:notebook_with_decorative_cover", "📕:closed_book", "📖:book open",
  "📗:green_book", "📘:blue_book", "📙:orange_book", "📚:books study", "📓:notebook",
  "📒:ledger", "📃:page_with_curl", "📜:scroll", "📄:page_facing_up file", "📰:newspaper",
  "🗞️:newspaper_roll", "📑:bookmark_tabs", "🔖:bookmark", "🏷️:label tag", "💰:moneybag cash",
  "🪙:coin", "💴:yen", "💵:dollar money cash", "💶:euro", "💷:pound", "💸:money_with_wings",
  "💳:credit_card", "🧾:receipt", "💹:chart", "✉️:envelope mail", "📧:e_mail email",
  "📨:incoming_envelope", "📩:envelope_with_arrow", "📤:outbox_tray", "📥:inbox_tray",
  "📦:package box", "📫:mailbox", "📪:mailbox_closed", "📬:mailbox_with_mail", "📭:mailbox_with_no_mail",
  "📮:postbox", "🗳️:ballot_box", "✏️:pencil2 edit", "✒️:black_nib", "🖋️:fountain_pen",
  "🖊️:pen", "🖌️:paintbrush", "🖍️:crayon", "📝:memo note write", "💼:briefcase work",
  "📁:file_folder", "📂:open_file_folder", "🗂️:card_index_dividers", "📅:date calendar",
  "📆:calendar", "🗒️:spiral_notepad", "🗓️:spiral_calendar", "📇:card_index", "📈:chart_with_upwards_trend stonks",
  "📉:chart_with_downwards_trend", "📊:bar_chart", "📋:clipboard", "📌:pushpin pin", "📍:round_pushpin",
  "📎:paperclip attach", "🖇️:paperclips", "📏:straight_ruler", "📐:triangular_ruler",
  "✂️:scissors cut", "🗃️:card_file_box", "🗄️:file_cabinet", "🗑️:wastebasket trash delete",
  "🔒:lock locked", "🔓:unlock", "🔏:lock_with_ink_pen", "🔐:closed_lock_with_key", "🔑:key",
  "🗝️:old_key", "🔨:hammer ban", "🪓:axe", "⛏️:pick minecraft", "⚒️:hammer_and_pick",
  "🛠️:hammer_and_wrench tools", "🗡️:dagger", "⚔️:crossed_swords fight pvp", "💣:bomb",
  "🪃:boomerang", "🏹:bow_and_arrow", "🛡️:shield defense", "🪚:carpentry_saw", "🔧:wrench fix",
  "🪛:screwdriver", "🔩:nut_and_bolt", "⚙️:gear settings", "🗜️:clamp", "⚖️:balance_scale",
  "🦯:white_cane", "🔗:link chain", "⛓️‍💥:broken_chain", "⛓️:chains", "🪝:hook", "🧰:toolbox",
  "🧲:magnet", "🪜:ladder", "⚗️:alembic", "🧪:test_tube", "🧫:petri_dish", "🧬:dna",
  "🔬:microscope", "🔭:telescope", "📡:satellite", "💉:syringe", "🩸:drop_of_blood", "💊:pill",
  "🩹:adhesive_bandage", "🩼:crutch", "🩺:stethoscope", "🩻:x_ray", "🚪:door", "🛗:elevator",
  "🪞:mirror", "🪟:window", "🛏️:bed sleep", "🛋️:couch_and_lamp", "🪑:chair", "🚽:toilet",
  "🪠:plunger", "🚿:shower", "🛁:bathtub", "🪤:mouse_trap", "🪒:razor", "🧴:lotion_bottle",
  "🧷:safety_pin", "🧹:broom", "🧺:basket", "🧻:roll_of_paper", "🪣:bucket", "🧼:soap",
  "🫧:bubbles", "🪥:toothbrush", "🧽:sponge", "🧯:fire_extinguisher", "🛒:shopping_cart",
  "🚬:smoking", "⚰️:coffin rip", "🪦:headstone rip", "⚱️:funeral_urn", "🧿:nazar_amulet",
  "🪬:hamsa", "🗿:moyai moai stone face", "🪧:placard", "🪪:identification_card id",
].join("|"));

const SYMBOLS = parse([
  "🏧:atm", "🚮:put_litter_in_its_place", "🚰:potable_water", "♿:wheelchair", "🚹:mens",
  "🚺:womens", "🚻:restroom", "🚼:baby_symbol", "🚾:wc", "🛂:passport_control", "🛃:customs",
  "🛄:baggage_claim", "🛅:left_luggage", "⚠️:warning alert", "🚸:children_crossing", "⛔:no_entry",
  "🚫:no_entry_sign ban", "🚳:no_bicycles", "🚭:no_smoking", "🚯:do_not_litter", "🚱:non_potable_water",
  "🚷:no_pedestrians", "📵:no_mobile_phones", "🔞:underage 18", "☢️:radioactive", "☣️:biohazard",
  "⬆️:arrow_up up", "↗️:arrow_upper_right", "➡️:arrow_right right", "↘️:arrow_lower_right",
  "⬇️:arrow_down down", "↙️:arrow_lower_left", "⬅️:arrow_left left", "↖️:arrow_upper_left",
  "↕️:arrow_up_down", "↔️:left_right_arrow", "↩️:leftwards_arrow_with_hook", "↪️:arrow_right_hook",
  "⤴️:arrow_heading_up", "⤵️:arrow_heading_down", "🔃:arrows_clockwise", "🔄:arrows_counterclockwise refresh",
  "🔙:back", "🔚:end", "🔛:on", "🔜:soon", "🔝:top", "🛐:place_of_worship",
  "⚛️:atom_symbol", "🕉️:om", "✡️:star_of_david", "☸️:wheel_of_dharma", "☯️:yin_yang",
  "✝️:latin_cross", "☦️:orthodox_cross", "☪️:star_and_crescent", "☮️:peace_symbol", "🕎:menorah",
  "🔯:six_pointed_star", "🪯:khanda", "♈:aries", "♉:taurus", "♊:gemini", "♋:cancer", "♌:leo",
  "♍:virgo", "♎:libra", "♏:scorpius", "♐:sagittarius", "♑:capricorn", "♒:aquarius", "♓:pisces",
  "⛎:ophiuchus", "🔀:twisted_rightwards_arrows shuffle", "🔁:repeat", "🔂:repeat_one",
  "▶️:arrow_forward play", "⏩:fast_forward", "⏭️:next_track_button", "⏯️:play_or_pause_button",
  "◀️:arrow_backward", "⏪:rewind", "⏮️:previous_track_button", "🔼:arrow_up_small", "⏫:arrow_double_up",
  "🔽:arrow_down_small", "⏬:arrow_double_down", "⏸️:pause_button", "⏹️:stop_button",
  "⏺️:record_button", "⏏️:eject_button", "🎦:cinema", "🔅:low_brightness", "🔆:high_brightness",
  "📶:signal_strength", "🛜:wireless wifi", "📳:vibration_mode", "📴:mobile_phone_off",
  "♀️:female_sign", "♂️:male_sign", "⚧️:transgender_symbol", "✖️:heavy_multiplication_x",
  "➕:heavy_plus_sign plus", "➖:heavy_minus_sign minus", "➗:heavy_division_sign", "🟰:heavy_equals_sign",
  "♾️:infinity", "‼️:bangbang", "⁉️:interrobang", "❓:question what", "❔:grey_question",
  "❕:grey_exclamation", "❗:exclamation bang", "〰️:wavy_dash", "💱:currency_exchange",
  "💲:heavy_dollar_sign", "⚕️:medical_symbol", "♻️:recycle", "⚜️:fleur_de_lis", "🔱:trident",
  "📛:name_badge", "🔰:beginner", "⭕:o circle", "✅:white_check_mark check yes done",
  "☑️:ballot_box_with_check", "✔️:heavy_check_mark", "❌:x cross no wrong", "❎:negative_squared_cross_mark",
  "➰:curly_loop", "➿:loop", "〽️:part_alternation_mark", "✳️:eight_spoked_asterisk",
  "✴️:eight_pointed_black_star", "❇️:sparkle", "©️:copyright", "®️:registered", "™️:tm",
  "#️⃣:hash", "*️⃣:asterisk", "0️⃣:zero 0", "1️⃣:one 1", "2️⃣:two 2", "3️⃣:three 3", "4️⃣:four 4",
  "5️⃣:five 5", "6️⃣:six 6", "7️⃣:seven 7", "8️⃣:eight 8", "9️⃣:nine 9", "🔟:keycap_ten 10",
  "🔠:capital_abcd", "🔡:abcd", "🔢:1234", "🔣:symbols", "🔤:abc", "🅰️:a", "🆎:ab", "🅱️:b",
  "🆑:cl", "🆒:cool", "🆓:free", "ℹ️:information_source info", "🆔:id", "Ⓜ️:m", "🆕:new",
  "🆖:ng", "🅾️:o2", "🆗:ok", "🅿️:parking", "🆘:sos help", "🆙:up", "🆚:vs versus",
  "🔴:red_circle", "🟠:orange_circle", "🟡:yellow_circle", "🟢:green_circle", "🔵:large_blue_circle",
  "🟣:purple_circle", "🟤:brown_circle", "⚫:black_circle", "⚪:white_circle", "🟥:red_square",
  "🟧:orange_square", "🟨:yellow_square", "🟩:green_square", "🟦:blue_square", "🟪:purple_square",
  "🟫:brown_square", "⬛:black_large_square", "⬜:white_large_square", "🔶:large_orange_diamond",
  "🔷:large_blue_diamond", "🔺:small_red_triangle", "🔻:small_red_triangle_down", "💠:diamond_shape_with_a_dot_inside",
  "🔘:radio_button", "🔳:white_square_button", "🔲:black_square_button",
].join("|"));

const FLAGS = parse([
  "🏁:checkered_flag race", "🚩:triangular_flag_on_post red flag", "🎌:crossed_flags", "🏴:black_flag",
  "🏳️:white_flag surrender", "🏳️‍🌈:rainbow_flag pride", "🏳️‍⚧️:transgender_flag", "🏴‍☠️:pirate_flag",
  "🇦🇫:afghanistan af", "🇦🇱:albania al", "🇩🇿:algeria dz", "🇦🇷:argentina ar", "🇦🇲:armenia am",
  "🇦🇺:australia au", "🇦🇹:austria at", "🇦🇿:azerbaijan az", "🇧🇭:bahrain bh", "🇧🇩:bangladesh bd",
  "🇧🇾:belarus by", "🇧🇪:belgium be", "🇧🇴:bolivia bo", "🇧🇦:bosnia ba", "🇧🇷:brazil br",
  "🇧🇬:bulgaria bg", "🇨🇦:canada ca", "🇨🇱:chile cl", "🇨🇳:china cn", "🇨🇴:colombia co",
  "🇭🇷:croatia hr", "🇨🇺:cuba cu", "🇨🇾:cyprus cy", "🇨🇿:czechia cz", "🇩🇰:denmark dk",
  "🇪🇨:ecuador ec", "🇪🇬:egypt eg", "🇪🇪:estonia ee", "🇪🇹:ethiopia et", "🇪🇺:european_union eu",
  "🇫🇮:finland fi", "🇫🇷:france fr", "🇬🇪:georgia ge", "🇩🇪:germany de", "🇬🇭:ghana gh",
  "🇬🇷:greece gr", "🇭🇰:hong_kong hk", "🇭🇺:hungary hu", "🇮🇸:iceland is", "🇮🇳:india in",
  "🇮🇩:indonesia id", "🇮🇷:iran ir", "🇮🇶:iraq iq", "🇮🇪:ireland ie", "🇮🇱:israel il",
  "🇮🇹:italy it", "🇯🇲:jamaica jm", "🇯🇵:japan jp", "🇯🇴:jordan jo", "🇰🇿:kazakhstan kz",
  "🇰🇪:kenya ke", "🇰🇼:kuwait kw", "🇱🇻:latvia lv", "🇱🇧:lebanon lb", "🇱🇹:lithuania lt",
  "🇱🇺:luxembourg lu", "🇲🇾:malaysia my", "🇲🇽:mexico mx", "🇲🇩:moldova md", "🇲🇳:mongolia mn",
  "🇲🇦:morocco ma", "🇳🇱:netherlands nl", "🇳🇿:new_zealand nz", "🇳🇬:nigeria ng", "🇰🇵:north_korea kp",
  "🇲🇰:north_macedonia mk", "🇳🇴:norway no", "🇴🇲:oman om", "🇵🇰:pakistan pk", "🇵🇸:palestine ps",
  "🇵🇦:panama pa", "🇵🇾:paraguay py", "🇵🇪:peru pe", "🇵🇭:philippines ph", "🇵🇱:poland pl",
  "🇵🇹:portugal pt", "🇶🇦:qatar qa", "🇷🇴:romania ro", "🇷🇺:russia ru", "🇸🇦:saudi_arabia sa",
  "🇷🇸:serbia rs", "🇸🇬:singapore sg", "🇸🇰:slovakia sk", "🇸🇮:slovenia si", "🇿🇦:south_africa za",
  "🇰🇷:south_korea kr", "🇪🇸:spain es", "🇱🇰:sri_lanka lk", "🇸🇪:sweden se", "🇨🇭:switzerland ch",
  "🇸🇾:syria sy", "🇹🇼:taiwan tw", "🇹🇭:thailand th", "🇹🇳:tunisia tn", "🇹🇷:turkey tr",
  "🇺🇦:ukraine ua", "🇦🇪:united_arab_emirates uae ae", "🇬🇧:united_kingdom uk gb",
  "🇺🇸:united_states us usa", "🇺🇾:uruguay uy", "🇺🇿:uzbekistan uz", "🇻🇪:venezuela ve",
  "🇻🇳:vietnam vn", "🇾🇪:yemen ye", "🇺🇳:united_nations un",
].join("|"));

export const EMOJI_CATEGORIES: EmojiCategory[] = [
  { id: "smileys", label: "Smileys & Emotion", icon: "😀", items: SMILEYS },
  { id: "people", label: "People & Body", icon: "👋", items: PEOPLE },
  { id: "nature", label: "Animals & Nature", icon: "🦊", items: NATURE },
  { id: "food", label: "Food & Drink", icon: "🍕", items: FOOD },
  { id: "travel", label: "Travel & Places", icon: "🚀", items: TRAVEL },
  { id: "activities", label: "Activities", icon: "🎮", items: ACTIVITIES },
  { id: "objects", label: "Objects", icon: "💡", items: OBJECTS },
  { id: "symbols", label: "Symbols", icon: "❤️", items: SYMBOLS },
  { id: "flags", label: "Flags", icon: "🏳️", items: FLAGS },
];

export const ALL_EMOJIS: EmojiItem[] = EMOJI_CATEGORIES.flatMap((c) => c.items);

/** Shortcode map including popular Discord/chat aliases. */
export const EMOJI_SHORTCODES: Record<string, string> = (() => {
  const m: Record<string, string> = {};
  for (const item of ALL_EMOJIS) {
    if (item.n && !m[item.n]) m[item.n] = item.e;
  }
  const aliases: Record<string, string> = {
    lol: "🤣", lmao: "🤣", xd: "😆", pog: "😮", gg: "🎮",
    clown: "🤡", moai: "🗿", cap: "🧢", goat: "🐐",
    check: "✅", cross: "❌", mic: "🎤", music: "🎵",
    sad: "😢", mad: "😡", love: "❤️", ok: "👌",
    "+1": "👍", "-1": "👎", peace: "✌️", pray: "🙏",
    salute: "🫡", melt: "🫠", sus: "🤨", rip: "🪦",
    party: "🥳", cool: "😎", nerd: "🤓", mindblown: "🤯",
    smh: "🤦", idk: "🤷", slay: "💅", lit: "🔥",
  };
  for (const [k, v] of Object.entries(aliases)) {
    if (!m[k]) m[k] = v;
  }
  return m;
})();

export function searchEmojis(query: string, limit = 80): EmojiItem[] {
  const q = query.trim().toLowerCase().replace(/^:/, "").replace(/:$/, "");
  if (!q) return [];
  const exact: EmojiItem[] = [];
  const prefix: EmojiItem[] = [];
  const sub: EmojiItem[] = [];
  for (const item of ALL_EMOJIS) {
    if (item.n === q) exact.push(item);
    else if (item.n.startsWith(q) || item.k.startsWith(q)) prefix.push(item);
    else if (item.k.includes(q)) sub.push(item);
  }
  return [...exact, ...prefix, ...sub].slice(0, limit);
}

const RECENT_KEY = "quorum.emoji.recent.v1";
const RECENT_MAX = 32;

export function getRecentEmojis(): EmojiItem[] {
  try {
    const raw = localStorage.getItem(RECENT_KEY);
    if (!raw) return [];
    const arr = JSON.parse(raw) as string[];
    const byGlyph = new Map(ALL_EMOJIS.map((x) => [x.e, x]));
    return arr.map((e) => byGlyph.get(e) ?? { e, n: "", k: "" });
  } catch {
    return [];
  }
}

export function recordRecentEmoji(emoji: string) {
  try {
    const cur = getRecentEmojis().map((x) => x.e).filter((e) => e !== emoji);
    const next = [emoji, ...cur].slice(0, RECENT_MAX);
    localStorage.setItem(RECENT_KEY, JSON.stringify(next));
  } catch { /* ignore */ }
}
