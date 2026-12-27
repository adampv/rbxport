// The iPad's entry file. Settings and touch handling go in before upstream's own start-up code.
import { seedDefaults } from "./defaults";
import { installMenuButton } from "./menu";
import { installTapRules } from "./taps";
import { installTouchGestures } from "./touch";
import "./ipad.css";

seedDefaults();
installTouchGestures();
installTapRules();
installMenuButton();
void import("../main");
