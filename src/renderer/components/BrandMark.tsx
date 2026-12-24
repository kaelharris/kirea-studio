import React from "react";
import { KireaWingedMuse } from "./BrandIcons";

interface BrandMarkProps {
  size?: number;
  showWordmark?: boolean;
}

export const BrandMark: React.FC<BrandMarkProps> = ({
  size = 32,
  showWordmark = false,
}) => {
  return (
    <div className="inline-flex items-center gap-2.5 select-none">
      <KireaWingedMuse size={size} />
      {showWordmark && (
        <div className="hidden min-[1280px]:flex flex-col leading-none">
          <span className="font-sans text-[13px] font-bold tracking-[0.14em] text-fg uppercase">
            Kirea
          </span>
          <span className="mt-0.5 font-mono text-[9.5px] font-medium tracking-[0.2em] uppercase text-sand-muted">
            Atelier
          </span>
        </div>
      )}
    </div>
  );
};
