class ModVariableHoisted {
  function this_function_uses_hoisted_variables() {
    var one: int = 10;

    if (one > 5) {
      var two: int = 15;

      one += two;
    }

    theGame
      .GetGuiManager()
      .ShowNotification("the integer's value is : " + one);
  }
}
