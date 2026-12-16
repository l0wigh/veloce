// `if (await confirm({ title, message, confirmLabel, danger: true })) …`
export interface ConfirmRequest {
  title: string;
  message: string;
  confirmLabel?: string;
  danger?: boolean;
}

class Confirms {
  current = $state.raw<(ConfirmRequest & { done: (ok: boolean) => void }) | null>(null);
}

export const confirms = new Confirms();

export function confirm(request: ConfirmRequest): Promise<boolean> {
  confirms.current?.done(false);
  return new Promise((resolve) => {
    confirms.current = {
      ...request,
      done: (ok) => {
        confirms.current = null;
        resolve(ok);
      },
    };
  });
}
