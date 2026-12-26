# The Missing Bounce · recording script

Read the lines below against the music-only video. Times are measured from the start of the movie. The numbers on the animated graphs follow the spring’s own clock.

Pronounce **fframes** as **eff eff frames** and **Anime.js** as **anime jay ess**. The reference has a finger snap at 00:36.31 when frame 401 crosses the limit. If you want that beat, record a snap or leave a short pause.

## 00:00.02 · The missing bounce

**00:00.14**  Here is how the most popular animation engines

**00:03.06**  all suck in spring animation.

**00:05.67**  Take Remotion.

**00:07.31**  Here is the animation you define.

**00:09.99**  Use Remotion’s own estimate for the duration,

**00:13.93**  and look what happens.

**00:15.78**  It simply cuts off a twelve-pixel bounce!

**00:20.38**  The limit was five.

**00:22.98**  How did it miss that?

## 00:24.44 · The two sampling loops

**00:24.65**  Here’s the actual code.

**00:26.16**  Remotion finds a frame that’s close enough, then looks ahead.

**00:31.08**  In this example, twenty more frames pass the test.

**00:34.66**  And on the very next one?

**00:37.10**  Out it goes.

**00:38.60**  Anime.js uses a similar loop.

**00:41.43**  It checks for a fifth of a second.

## 00:44.36 · The question

**00:44.42**  But how long would you have to watch to be sure?

**00:48.11**  In fframes, we can work that out before the spring even moves.

**00:51.66**  Let me show you.

**00:53.47**  Imagine this dot a weight on a spring.

## 00:55.70 · Pull and damping

**00:55.88**  Pull it twice as far, and the spring pulls back twice as hard.

**01:00.02**  Let go.

**01:01.17**  It picks up speed, so it sails straight past the target.

**01:05.05**  Damping acts like a brake.

**01:07.13**  The faster you go, the harder it pushes back.

**01:10.27**  Add those forces and divide by the mass.

**01:13.38**  That’s the acceleration.

## 01:14.94 · Zoom in

**01:15.19**  Now trace the dot as time goes by.

**01:17.87**  Each swing’s smaller. Looks still, right?

**01:21.00**  Zoom in. There it is again!

**01:24.13**  Mathematically, that wobble goes on forever.

**01:27.30**  So how big could the next swing possibly be?

## 01:30.01 · The two factors

**01:30.24**  Here’s the lovely bit. The distance from the target has two parts.

**01:33.48**  This wave swings between minus one and one.

**01:37.19**  This number shrinks with time.

**01:39.08**  Multiply them together,

**01:40.73**  and the shrinking number tells us the biggest wobble.

## 01:44.16 · The two curves

**01:44.44**  Draw it above the target, and again below.

**01:47.31**  Now the dot has to stay between those two curves.

**01:49.96**  See what happens at frame 400?

**01:52.99**  There’s still room to escape.

**01:54.97**  But once both curves fit inside the yellow band,

**01:59.17**  the dot stays in there for good.

## 02:01.49 · Solve for time

**02:01.75**  So when does that shrinking number reach five?

**02:04.24**  The logarithm just runs the shrinking rule backwards.

**02:07.98**  We get nine seconds.

**02:11.28**  That’s a safe time. The dot might be settled sooner.

## 02:15.20 · The fframes cutoff

**02:15.34**  By default, fframes uses a much tighter limit.

**02:18.99**  Tiny enough that progress always rounds to one.

**02:22.19**  For this slow spring, that’s thirty seconds.

**02:25.54**  Want a shorter loop? Set an end time.

**02:28.68**  The trick is knowing how far the dot can still go.
