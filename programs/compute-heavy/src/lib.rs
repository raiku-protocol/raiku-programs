use anchor_lang::prelude::*;

declare_id!("FM8CjRe2NgPUcF7z9CdfhM6XuZCfTgZutnfoUSp6da3a");

#[program]
pub mod compute_heavy {
    use super::*;

    pub fn initialize(ctx: Context<Initialize>) -> Result<()> {
        msg!("Greetings from: {:?}", ctx.program_id);
        Ok(())
    }
}

#[derive(Accounts)]
pub struct Initialize {}
