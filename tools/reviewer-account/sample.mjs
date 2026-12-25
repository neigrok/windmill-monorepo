// The invented person a store's reviewer signs in as: a journal whose pages speak to each other, so that echoes stand in it,
// five weeks of workouts, and three roadmaps under way. Every day is counted back from the day the account is filled.
// Nothing here is anyone's: write nothing real into it.

export const name = 'Jo Miller';

// Each page by how many days ago it was written.
export const pages = [
  [1, 'Soup on the stove by six. I walked down to the river first, without my phone, and the whole evening felt longer for it.'],
  [2, 'Called my sister on the way back from the gym. We talked about nothing much, for an hour. I should stop waiting for a reason to ring her.'],
  [3, 'Second lesson on the water. I let go of the tiller when the gust came, and the boat simply turned into the wind and waited for me. She is kinder than I thought.'],
  [5, 'Fixed the wobbly shelf. It took ten minutes, after a month of meaning to.'],
  [6, 'Up early. The bakery had just put its lights on. I got more done before eight than I did all of yesterday.'],
  [8, 'Tried the new soup recipe. Too much salt, and we ate all of it anyway.'],
  [9, 'Practised the bowline at the kitchen table until the kettle boiled over. Ten in a row with my eyes shut.'],
  [11, 'Heavy legs, heavy day. I went to the gym anyway and it was the best session this month. It is never the training I regret, only the evenings I skip it.'],
  [13, 'Met Ana for coffee. She is learning to sail too, so now there are two of us and I cannot quietly give up.'],
  [15, 'First lesson. I was afraid of the boom for about an hour and then forgot about it. Cold hands, big grin.'],
  [17, 'Rain all afternoon. Slow music, slow work, a long bath.'],
  [20, 'Moved the desk nearer to the window. I sat there for an hour doing nothing, and it did not feel like wasting time.'],
  [24, 'Booked the sailing course. I read the page four times before I pressed the button. If I wait until I feel ready I will be waiting in ten years.'],
  [29, 'Quiet day. Repotted the basil. It had been asking for weeks.'],
  [34, 'Skipped the gym and told myself I was tired. I was not tired, I was bored. By nine I was cross with the whole house.'],
  [41, 'I put the phone in a drawer at seven and read two chapters. Slept like a stone.'],
  [52, 'My sister rang and I let it go to voicemail, and then thought about it all evening. I always feel lighter after we talk, and I still put it off.'],
  [66, 'Swam before work. Cold for a minute, then easy. The morning was mine before anyone else wanted it.'],
  [83, 'Watched the boats from the bridge at lunch. I have wanted to learn for years, and every year I say next summer.'],
  [104, 'Could not sleep. Scrolled until one, then lay there with my head full of other people.'],
  [120, 'The long walk home did more for me than the holiday did. No headphones, no phone. I came in with the evening still ahead of me.'],
  [149, 'Dinner for six. The soup was the plain one Mum used to make, and it was the only bowl anyone finished.'],
  [181, 'Signed up at the gym. I give it three weeks. The man at the desk said everyone does.'],
  [214, 'At the lake with my sister. She asked why I never took the boat out. I said I was scared of looking stupid, and it sounded so small out loud.'],
  [240, 'I left my phone at home and walked down to the river. The water was high, and nobody else was about.'],
  [301, 'A birthday. I wrote a list of things to learn this year, and sailing is at the top of it again.'],
];

// A routine's line: its movement, sets, reps, load in kg and rest in seconds. A lift that `climbs` was lighter in earlier workouts.
const lift = (exercise, sets, reps, kg, restSeconds) => ({ exercise, sets, reps, kg, restSeconds, climbs: true });
const steady = (exercise, sets, reps, kg, restSeconds) => ({ exercise, sets, reps, kg, restSeconds, climbs: false });

export const routines = [
  { name: 'Upper A', entries: [lift('bench-press', 4, 5, 70, 180), lift('barbell-row', 4, 8, 55, 120),
    lift('overhead-press', 3, 8, 37.5, 120), steady('lateral-raise', 3, 12, 8, 60)] },
  { name: 'Lower A', entries: [lift('back-squat', 4, 5, 90, 180), lift('romanian-deadlift', 3, 8, 70, 120),
    steady('leg-press', 3, 10, 120, 120)] },
];

// Each finished workout: how many days ago, its routine, and how many steps of 2.5 kg its climbing lifts still had to go.
export const workouts = [
  [36, 'Upper A', 3], [33, 'Lower A', 4], [31, 'Upper A', 3], [29, 'Lower A', 3], [26, 'Upper A', 2], [24, 'Lower A', 3],
  [21, 'Upper A', 2], [18, 'Lower A', 2], [15, 'Upper A', 1], [11, 'Lower A', 1], [8, 'Upper A', 1], [5, 'Lower A', 0], [2, 'Upper A', 0],
];

export const weighIns = [[36, 74.2], [29, 73.9], [22, 73.9], [15, 73.4], [8, 73.1], [1, 72.8]];

// Each roadmap's steps: a key, a name, its colour, what it asks, what it follows; then the steps done, in the order they were.
export const roadmaps = [
  { title: 'Learn to sail', done: ['choose', 'vest', 'parts', 'tie'], steps: [
    ['choose', 'Choose a sailing course', 'terracotta', 'Pick a beginner course near you.', []],
    ['parts', 'Name the boat parts', 'sky', 'Hull, mast, boom, sheets and tiller.', ['choose']],
    ['vest', 'Fit a life jacket', 'olive', 'Snug at the shoulders, and easy to move in.', ['choose']],
    ['read', 'Read the wind', 'sky', 'Learn to spot shifts in wind direction from the water, the telltales and the flag.', ['parts']],
    ['rig', 'Rig the boat', 'terracotta', 'Step the mast and run the sheets.', ['parts']],
    ['tie', 'Tie a bowline', 'olive', 'Tie a secure loop that is easy to undo, then practise it with your eyes closed.', ['choose']],
    ['way', 'Learn who gives way', 'sky', 'Port, starboard, and the boat to leeward.', ['parts']],
    ['capsize', 'Practise a capsize', 'terracotta', 'Tip her over in shallow water and right her again.', ['vest']],
    ['leave', 'Leave the dock', 'terracotta', 'Cast off safely and steer clear of the dock.', ['rig', 'read']],
    ['steer', 'Steer a straight course', 'sky', 'Pick a mark on the shore and hold it.', ['leave']],
    ['tack', 'Tack and gybe', 'terracotta', 'Turn through the wind, both ways.', ['steer']],
    ['tri', 'Sail a triangle', 'olive', 'Practise reaching, tacking and returning to start.', ['tack']],
    ['dock', 'Dock under sail', 'olive', 'Come in slowly and stop at the dock.', ['tack']],
    ['solo', 'Sail solo', 'gold', 'Plan and sail a short route on your own.', ['tri']],
  ] },
  { title: 'Run a first 10 km', done: ['shoes', 'walk', 'two'], steps: [
    ['shoes', 'Find shoes that fit', 'olive', 'Try them in the afternoon, when your feet are at their largest.', []],
    ['walk', 'Walk half an hour, three times a week', 'sky', 'The same three days, whatever the weather.', []],
    ['two', 'Run two minutes, walk two', 'terracotta', 'Slow enough to talk. Repeat it for twenty minutes.', ['shoes', 'walk']],
    ['easy', 'Run twenty minutes without stopping', 'terracotta', 'Slower than you think you should.', ['two']],
    ['strong', 'Do calf raises on the stairs', 'olive', 'Three sets of fifteen, twice a week.', ['shoes']],
    ['five', 'Run 5 km', 'terracotta', 'Any pace. Notice the third kilometre.', ['easy', 'strong']],
    ['long', 'Add one long run a week', 'sky', 'One more kilometre each week, and an easy week every fourth.', ['five']],
    ['ten', 'Run 10 km', 'gold', 'Pick a route that ends somewhere with breakfast.', ['long']],
  ] },
  { title: 'Cook without a recipe', done: ['knife', 'taste'], steps: [
    ['knife', 'Keep one knife sharp', 'terracotta', 'A few strokes on the steel each time you take it out.', []],
    ['taste', 'Taste at every stage', 'sky', 'Before the salt, after the salt, and once more at the end.', []],
    ['soup', 'Make one soup five times', 'olive', 'Change one thing each time, and write down which.', ['knife', 'taste']],
    ['acid', 'Finish with something sharp', 'sky', 'Lemon, vinegar or yoghurt, a little at a time.', ['taste']],
    ['fridge', 'Cook from what is there', 'olive', 'Choose three things before you open a cupboard.', ['soup', 'acid']],
    ['six', 'Feed six people', 'gold', 'Nothing you have not cooked before.', ['fridge']],
  ] },
];
