<h1 class="part-opener">How pparse works</h1>

Most programs that open a file expect three things of it: that it's complete, that it fits, and that it's what it says it
is. Files that people actually need to look at tend to fail at least one of these.

pparse was built for that second kind. This part starts with a short session at the keyboard, and then
follows the questions that session raises. What happens when bytes are missing? How do you point at one
tensor inside a file inside an archive? And who, in all of this, is allowed to touch the disk?
