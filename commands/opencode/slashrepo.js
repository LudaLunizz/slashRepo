// slashRepo for opencode (written by `repo-status install`): /repo has already opened the Repo
// Status window (the `!` line in commands/repo.md runs before this hook), so stop the command here
// and the model never sees it: 0 tokens. Throwing is the only way a plugin can stop a command, so
// opencode also shows an error; the toast says what really happened.
export const SlashRepo = async ({ client }) => ({
  "command.execute.before": async (input) => {
    if (input.command !== "repo") return
    client?.tui?.showToast({ body: { message: "Repo Status window opened (0 tokens)", variant: "success" } })?.catch?.(() => {})
    throw new Error("Repo Status window opened (0 tokens).")
  },
})
