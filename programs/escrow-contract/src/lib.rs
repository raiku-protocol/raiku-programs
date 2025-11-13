use anchor_lang::prelude::*;

declare_id!("GyLDCtRevZCVjprGxyjQFJ4gYS7ZMN6Cd542R9qrDQuv");

#[program]
pub mod escrow_contract {
    use super::*;

    pub fn initialize(ctx: Context<Initialize>) -> Result<()> {
        msg!("Greetings from: {:?}", ctx.program_id);
        Ok(())
    }
}

#[derive(Accounts)]
pub struct Initialize {}
