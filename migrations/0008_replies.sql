-- Answers to a certain message. What the answer quotes is looked up when it's
-- read, so taking a message back also takes it out of the quotes.
ALTER TABLE messages ADD COLUMN reply_to INTEGER;
